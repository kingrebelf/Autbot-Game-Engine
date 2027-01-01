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
const SURF_ROCK: i32 = 8;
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

// A stone split by frost or heat: which of its fourteen faces a point of the round mesh with this normal falls on (xyz), and how
// far the point stood out over that face (w: 1 and more where it is struck off). No two faces lie equally deep.
fn split_face(own: u32, n: vec3f) -> vec4f {
    var best = vec4f(n, 0.0);
    for (var f = 0u; f < 14u; f++) {
        let fy = 1.0 - (f32(f) + 0.9 * rand_u(own + 3u * f)) / 9.0;
        let th = (f32(f) + 0.8 * rand_u(own + 5u * f + 1u)) * 2.3999632;
        let fr = sqrt(max(1.0 - fy * fy, 0.0));
        let nf = vec3f(cos(th) * fr, fy, sin(th) * fr);
        let q = dot(n, nf) / (0.54 + 0.42 * rand_u(own + 7u * f + 2u));
        if (q > best.w) { best = vec4f(nf, q); }
    }
    return best;
}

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

// Some way off the leaves of a broadleaf spray are a few pixels each, and the mip that suits the spray has melted them into
// an oval of green. It is read this much finer there: the leaves keep their outlines and the sky its gaps, and temporal
// anti-aliasing smooths what is left. (Not where a leaf is finer than a pixel: there it would only be noise.)
fn leaf_mip(layer: i32, duv1: vec2f, duv2: vec2f) -> f32 {
    if (layer > 3) { return 1.0; }
    let lod = log2(max(max(length(duv1), length(duv2)) * 1024.0, 1e-3));
    return mix(1.0, 0.36, smoothstep(1.4, 2.6, lod) * (1.0 - smoothstep(5.0, 6.4, lod)));
}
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
// How light and yellow (+) or dark and bluish (-) the green of arch 0-9 is: oak, oak2, birch, birch2, beech, maple, pine, pine2,
// spruce, spruce2.
const KIND_GREEN = array<f32, 10>(-0.36, -0.14, 0.44, 0.30, 0.02, 0.36, -0.12, 0.04, -0.42, -0.30);
const LEAF_FULL: f32 = 1.15; // sprays far off: a little fuller than their texture, for the leaves behind the first ones
const NEEDLE_FULL: f32 = 1.45; // (needles stand all round their shoot; the card has only those in its plane)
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

var<private> g_gust: f32; // the gust at the vertex wind_offset was last asked about (0..1)

fn wind_offset(world: vec3f, weight: f32, phase: f32) -> vec3f {
    let t = G.cam_pos.w;
    let s = G.fog.w;
    // gust fronts as travelling waves (the grass uses noise, see wind_gust; this runs for every tree vertex in
    // six passes, so it is two sines): wavy bands across the wind, moving downwind at 9 m/s
    let wd = vec2f(0.9439, 0.3304);
    let ga = dot(world.xz, wd) - t * 9.0;
    let gc = dot(world.xz, vec2f(-wd.y, wd.x));
    let gv = smoothstep(-0.3, 0.8, 0.7 * sin(ga * 0.05 + 1.7 * sin(gc * 0.017 + 0.8)) + 0.4 * sin(ga * 0.021 + gc * 0.031 + 2.0));
    g_gust = gv;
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
fn fauna_pose(lp: vec3f, nn: vec3f, col: vec3f, uv: vec2f, code: u32, packed: u32, ipos: vec3f, sid: u32, scale: f32, ang: f32, d: f32, sun_h: f32, maxd: f32, cam: vec3f, wnd: vec4f, gp: vec2f, pl: vec4f) -> FaunaPose {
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
            c = vec3f(0.82, 0.82, 0.74);
            if (k > 0.30) { c = vec3f(0.80, 0.66, 0.10); }
            if (k > 0.52) { c = vec3f(0.78, 0.33, 0.05); }
            if (k > 0.72) { c = vec3f(0.22, 0.38, 0.78); }
            if (k > 0.86) { c = vec3f(0.27, 0.17, 0.10); }
            o.pat = vec3f(k, col.r, 30.0); // (the wing's markings: butterfly_wing)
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
            // (no two shine alike: some are fainter kinds, some half hidden in the grass)
            glow = (3.0 + 6.0 * r3) * flash + 0.1;
            // (the lantern swells with the flash, as a light seen at night does, and is never drawn smaller than
            // about a pixel across, or a distant one would flicker in and out between the pixels)
            let piv = vec3f(0.0, -0.002, -0.006) * scale;
            p = piv + (p - piv) * (0.3 + 0.38 * flash) * max(1.0, d * 0.0011 / 0.0055);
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
    // the season of the animal's own place, as the plants round it have it (veg vs: AX): x its phase (0 spring ..
    // 3 winter), y the winter's snow lying there, z the tropical dry season there, w how cold the place is (0 warm
    // .. 1 the cold of boreal country and colder); the camera's where the tile has no climate
    var pl = vec4f(G.season.x, G.season_c.y, G.season_c.x, 1.0 - smoothstep(0.30, 0.45, G.season_c.w));
    if (ax.c.z > 0.0) {
        let tp = ax.c.x + ax.c.y * ipos.y;
        season_set(ax.c.w, tp);
        pl = vec4f(g_sea.x, winter_snow(g_sea_winter, tp, ax.c.z - 1.0), g_sea_dry * tropical_dry_share(ax.c.z - 1.0), 1.0 - smoothstep(0.30, 0.45, tp));
    }
    let f = fauna_pose(v.pos * scale, v.normal.xyz, v.color.rgb, v.uv, (v.flags >> 20u) & 0xffu, packed, ipos, sid, scale, ang, d, sun_h, arch.lod_d.w, cam_l, wnd, gp, pl);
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
    o.uv.x = f.pat.y; // (a butterfly's wing: how deep inside its outline; imp is flat over a triangle)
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

// ---- the large animals (beasts.rs): a skeleton posed afresh for every vertex -------------------------------------
const MAT_BEAST: u32 = 8u;
const BZ_RIG: u32 = 80u;       // where the rigs start in `archs` (renderer.rs MAX_ARCH), six entries to a kind
const BZ_HAIR: u32 = 0u;
const BZ_HORN: u32 = 1u;
const BZ_HOOF: u32 = 2u;
const BZ_EYE: u32 = 3u;
const BZ_NOSE: u32 = 4u;
const BZ_ANTLER: u32 = 5u;
const BZ_EAR: u32 = 6u;
// The ground at q (x, z in the camera's tangent frame) from the map of it (common.wgsl HG_AT): its height, its rise
// to a metre along x and z, and how far the map can be trusted there (0 beyond its edge).
fn hg_post(i: vec2u) -> f32 {
    let k = i.x + i.y * HG_N;
    let a = archs[HG_AT + 1u + (k >> 4u)];
    let c = k & 3u;
    switch ((k >> 2u) & 3u) {
        case 0u: { return a.lod_d[c]; }
        case 1u: { return a.bound[c]; }
        case 2u: { return a.thin[c]; }
        default: { return a.season[c]; }
    }
}
fn hg_at(q: vec2f) -> vec4f {
    let h = archs[HG_AT].lod_d;
    let u = (q - h.xy) / HG_STEP;
    let n = f32(HG_N - 1u);
    let e = min(min(u.x, u.y), n - max(u.x, u.y));
    if (h.z < 0.5 || e <= 0.0) { return vec4f(0.0); }
    let i = min(vec2u(u), vec2u(HG_N - 2u));
    let f = u - vec2f(i);
    let a = hg_post(i);
    let b = hg_post(i + vec2u(1u, 0u));
    let c = hg_post(i + vec2u(0u, 1u));
    let d = hg_post(i + vec2u(1u, 1u));
    return vec4f(mix(mix(a, b, f.x), mix(c, d, f.x), f.y), mix(b - a, d - c, f.y) / HG_STEP, mix(c - a, d - b, f.x) / HG_STEP, smoothstep(0.0, 8.0, e));
}
fn bz_j(kind: u32, i: u32) -> vec4f {
    let e = BZ_RIG + kind * 6u + (i >> 2u);
    switch (i & 3u) {
        case 0u: { return archs[e].lod_d; }
        case 1u: { return archs[e].bound; }
        case 2u: { return archs[e].thin; }
        default: { return archs[e].season; }
    }
}
// <beasts> (the test bench in beasts.rs poses the skeleton with this section alone)
// What an animal is doing, all in its own frame at instance scale 1 (metres; z ahead, x to its left).
struct Doing {
    kind: u32,
    dist: f32,    // how far it has come along its way (m): the phase of its legs, so a foot on the ground stays there
    speed: f32,   // m/s
    graze: f32,   // 0..1 head down in the grass
    alarm: f32,   // 0..1 head up, ears forward
    look: f32,    // the way the head turns (radians)
    creep: f32,   // 0..1 low on a stalk
    lie: f32,     // 0..1 lying with its legs under it
    stot: f32,    // 0..1 bounding on stiff legs
    slope: vec2f, // how much the ground rises to the left, and ahead
    t: f32,
    ph: f32,      // its own phase (radians)
};
struct Limb { r: mat3x3f, o: vec3f, t: vec3f };
fn bz_rx(a: f32) -> mat3x3f { let c = cos(a); let s = sin(a); return mat3x3f(1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c); }
fn bz_ry(a: f32) -> mat3x3f { let c = cos(a); let s = sin(a); return mat3x3f(c, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, c); }
fn bz_at(l: Limb, p: vec3f) -> vec3f { return l.r * (p - l.o) + l.t; }
// (in the plane of a leg: y, z) v turned by the turn cs (cosine, sine), and the turn that takes direction a to b
fn bz_turn(v: vec2f, cs: vec2f) -> vec2f { return vec2f(v.x * cs.x - v.y * cs.y, v.x * cs.y + v.y * cs.x); }
fn bz_between(a: vec2f, b: vec2f) -> vec2f {
    let k = 1.0 / max(length(a) * length(b), 1e-6);
    return vec2f(dot(a, b), a.x * b.y - a.y * b.x) * k;
}
// One foot in a gait: x how far ahead of where it stands at rest, y how high (0..1 of the gait's lift), z how far it
// is rolled over its toe. ph: its phase, 0 as it comes down; duty: the share of the stride it stays down.
fn bz_step(ph: f32, duty: f32, stride: f32) -> vec3f {
    let half = 0.5 * stride * duty;
    if (ph < duty) {
        let u = ph / duty;
        return vec3f(half * (1.0 - 2.0 * u), 0.0, 0.55 * smoothstep(0.72, 1.0, u));
    }
    let u = (ph - duty) / (1.0 - duty);
    // (it leaves the ground and comes back to it moving with the ground: a cubic through both)
    let v = -2.0 * half * (1.0 - duty) / duty;
    let u2 = u * u;
    let u3 = u2 * u;
    let z = -half * (2.0 * u3 - 3.0 * u2 + 1.0) + half * (3.0 * u2 - 2.0 * u3) + v * 0.6 * (2.0 * u3 - 3.0 * u2 + u);
    return vec3f(z, sin(3.14159265 * u) * (1.15 - 0.3 * u), 0.55 * (1.0 - u) + 0.75 * sin(3.14159265 * u));
}
struct Gaits { walk: f32, trot: f32, run: f32 };
fn bz_gaits(d: Doing, e2: vec4f) -> Gaits {
    let moving = smoothstep(0.02, 0.25, d.speed);
    let tr = smoothstep(e2.y * 0.85, e2.y * 1.25, d.speed);
    let ga = smoothstep(e2.z * 0.85, e2.z * 1.25, d.speed);
    return Gaits(moving * (1.0 - tr), tr * (1.0 - ga), ga);
}
// The place, the turn and the pivot of bone `b`.
fn bz_bone(b: u32, d: Doing) -> Limb {
    let k = d.kind;
    let e0 = bz_j(k, 19u);
    let e1 = bz_j(k, 20u);
    let e2 = bz_j(k, 21u);
    let e3 = bz_j(k, 22u);
    let H = e2.x;
    let g = bz_gaits(d, e2);
    let up = 1.0 - d.lie;
    let TAU = 6.2831853;
    let xw = d.dist / e0.x;
    let xt = d.dist / e0.y;
    let xg = d.dist / e0.z;
    // the trunk: two bobs to a stride of the walk and the trot, one to the gallop's, which also rocks and bends it
    var heave = -0.010 * H * g.walk * (1.0 - cos(2.0 * TAU * (xw - 0.20))) - H * g.trot * (0.030 + 0.022 * cos(2.0 * TAU * (xt - 0.21)));
    heave += H * g.run * (-0.055 + 0.050 * cos(TAU * (xg - 0.88)));
    var pitch = 0.012 * g.walk * sin(2.0 * TAU * xw) + 0.085 * g.run * cos(TAU * (xg - 0.60)) * (1.0 - d.stot);
    let flex = e3.y * g.run * cos(TAU * (xg - 0.95)) * (1.0 - d.stot);
    heave = mix(heave, -0.03 * H + 0.42 * H * bz_hop(xg), d.stot * g.run);
    heave -= 0.13 * H * d.creep * up;
    // (it lies down rump last, as grazers do, and gets up rump first)
    let down = e1.w * d.lie;
    heave -= down;
    pitch += 0.30 * sin(3.14159265 * d.lie) * (1.0 - e2.w) - atan(d.slope.y) * 0.85;
    pitch += e1.z / (0.45 * H) * d.graze * up;
    let sp = bz_j(k, 0u).xyz;
    let trunk_t = sp + vec3f(0.0, heave, 0.0);
    var chest = Limb(bz_rx(pitch + flex), sp, trunk_t);
    let pelvis = Limb(bz_rx(pitch - flex), sp, trunk_t);
    if (b == 0u) { return pelvis; }
    if (b == 1u) { return chest; }
    if (b >= 10u) {
        // a leg: the foot is put where the gait has it, and the joints follow
        let leg = (b - 10u) / 4u;       // left fore, right fore, left hind, right hind
        let hind = leg >= 2u;
        let right = (leg & 1u) == 1u;
        let sx = select(1.0, -1.0, right);
        let j0 = select(8u, 13u, hind);
        let m = vec3f(sx, 1.0, 1.0);
        let r0 = bz_j(k, j0).xyz * m;
        let r1 = bz_j(k, j0 + 1u).xyz * m;
        let r2 = bz_j(k, j0 + 2u).xyz * m;
        let r3 = bz_j(k, j0 + 3u).xyz * m;
        let r4 = bz_j(k, j0 + 4u).xyz * m;
        // when each foot comes down: a walk left hind, left fore, right hind, right fore; a trot in crossed pairs;
        // a gallop hind and hind, then fore and fore
        let ow = select(0.25, 0.0, hind) + select(0.0, 0.5, right);
        let ot = select(0.0, 0.5, hind != right);
        let og = select(0.42, 0.0, hind) + select(0.0, 0.11, right);
        let sw = bz_step(fract(xw - ow), 0.64, e0.x);
        let st = bz_step(fract(xt - ot), 0.42, e0.y);
        var sg = bz_step(fract(xg - og), select(0.20, 0.22, hind), e0.z);
        let sb = bz_step(fract(xg), 0.24, e0.z * 0.55);
        sg = mix(sg, vec3f(sb.x, 0.0, 0.3 * sb.y), d.stot);
        let lift = H * (g.walk * 0.075 * sw.y + g.trot * 0.15 * st.y + g.run * select(0.24, 0.27, hind) * sg.y);
        var fz = g.walk * sw.x + g.trot * st.x + g.run * sg.x;
        var toe = g.walk * sw.z + g.trot * st.z + g.run * sg.z;
        let air = d.stot * g.run * 0.40 * H * bz_hop(xg);
        // (a grazer standing sets one forefoot ahead of the other to reach the grass)
        fz += select(select(0.10, -0.07, right), 0.0, hind) * H * d.graze * up * (1.0 - g.walk);
        let P0 = bz_at(select_limb(chest, pelvis, hind), r0);
        var tgt = vec2f(lift + air + dot(d.slope, vec2f(r4.x, r4.z + fz)), r4.z + fz);
        toe = toe * up;
        var F = tgt - bz_turn(r4.yz - r3.yz, vec2f(cos(toe), sin(toe)));
        if (d.lie > 0.0) {
            // folded under it: forelegs bent double at the knee (a hunter's stretched out in front), hind legs drawn
            // up beside the belly
            var lf = vec2f(0.055, r1.z / H + 0.03 + select(0.03, -0.02, right));
            if (e2.w > 0.5) { lf = vec2f(0.045, r1.z / H + 0.40); }
            var ta = select(1.75, -0.75, e2.w > 0.5);
            if (hind) { lf = vec2f(0.050, r1.z / H + 0.04); ta = -0.85; }
            F = mix(F, lf * H, d.lie);
            toe = ta * d.lie;
        }
        // the shoulder and the hip swing with the foot
        let w = bz_between(r3.yz - r0.yz, F - P0.yz);
        let ua = atan2(w.y, w.x) * select(0.42, 0.50, hind);
        let uc = vec2f(cos(ua), sin(ua));
        let P1 = P0.yz + bz_turn(r1.yz - r0.yz, uc);
        // two bones between the elbow (stifle) and the fetlock: the knee bends ahead, the hock behind
        let l1 = length(r2.yz - r1.yz);
        let l2 = length(r3.yz - r2.yz);
        let dv = F - P1;
        let dl0 = max(length(dv), 1e-4);
        let dl = clamp(dl0, abs(l1 - l2) + 0.02 * H, (l1 + l2) * 0.9996);
        let dir = dv / dl0;
        F = P1 + dir * dl;
        let aa = (l1 * l1 - l2 * l2 + dl * dl) / (2.0 * dl);
        let hh = sqrt(max(l1 * l1 - aa * aa, 0.0)) * select(1.0, -1.0, hind);
        let P2 = P1 + dir * aa + vec2f(dir.y, -dir.x) * hh;
        let part = (b - 10u) & 3u;
        var cs = uc;
        var o = r0;
        var t = P0.yz;
        if (part == 1u) { cs = bz_between(r2.yz - r1.yz, P2 - P1); o = r1; t = P1; }
        if (part == 2u) { cs = bz_between(r3.yz - r2.yz, F - P2); o = r2; t = P2; }
        if (part == 3u) { cs = vec2f(cos(toe), sin(toe)); o = r3; t = F; }
        // (lying, the legs are pressed in under the belly)
        return Limb(mat3x3f(1.0, 0.0, 0.0, 0.0, cs.x, cs.y, 0.0, -cs.y, cs.x), o, vec3f(o.x + select(0.0, 0.05 * H * sx, hind) * d.lie, t));
    }
    if (b == 6u || b == 7u) {
        // the tail: hangs, swishes at flies, and stands up in alarm (streams out behind a hunter)
        let hunter = e2.w > 0.5;
        let fly = smoothstep(0.55, 0.9, sin(d.t * 0.6 + d.ph * 2.0)) * (1.0 - d.alarm);
        let sw = sin(d.t * 6.0 + d.ph) * 0.55 * fly * select(1.0, 0.4, hunter) + 0.10 * sin(d.t * 0.9 + d.ph * 3.0) + 0.12 * g.walk * sin(TAU * xw);
        let raise = select(1.55 * max(g.run, 0.55 * d.alarm * step(0.4, fract(d.ph * 3.7))), 0.75 * g.run + 0.35 * g.trot - 0.2 * d.creep, hunter) * select(1.0, 0.45, H > 1.05 && !hunter) + 0.55 * d.lie;
        let r = pelvis.r * bz_ry(sw) * bz_rx(raise);
        let j = bz_j(k, 5u).xyz;
        let base = bz_at(pelvis, j);
        if (b == 6u) { return Limb(r, j, base); }
        let j2 = bz_j(k, 6u).xyz;
        return Limb(r * bz_ry(sw * 1.3 * cos(d.t * 6.0 + d.ph - 0.9)) * bz_rx(0.25 * raise), j2, base + r * (j2 - j));
    }
    // the neck in two and the head: the neck nods with the walk, drops to graze and reaches out in a run; the head
    // keeps its own level through all of it
    let graze = d.graze;
    let idle = (1.0 - graze) * (1.0 - d.alarm) * (1.0 - g.run);
    let bob = g.walk * 0.055 * sin(2.0 * TAU * xw + 0.8) + 0.05 * g.run * sin(TAU * xg);
    var neck = e1.x * graze + (1.0 - graze) * (e3.x * g.run + 0.45 * e3.x * g.trot + 0.10 * g.walk + bob - 0.12 * d.alarm * (1.0 - g.run)) + idle * 0.08 * sin(d.t * 0.4 + d.ph);
    neck += 0.30 * d.creep * (1.0 - graze) + 0.10 * d.lie * (1.0 - d.alarm);
    let crop = graze * 0.05 * sin(d.t * 2.1 + d.ph * 5.0);
    let look = d.look * (1.0 - 0.6 * graze) + graze * 0.22 * sin(d.t * 0.31 + d.ph * 3.0);
    let j1 = bz_j(k, 1u).xyz;
    let m1 = chest.r * bz_ry(look * 0.35) * bz_rx(neck * 0.62);
    let n1 = bz_at(chest, j1);
    if (b == 2u) { return Limb(m1, j1, n1); }
    let j2 = bz_j(k, 2u).xyz;
    let n2 = n1 + m1 * (j2 - j1);
    let m2 = chest.r * bz_ry(look * 0.70) * bz_rx(neck);
    if (b == 3u) { return Limb(m2, j2, n2); }
    let jp = bz_j(k, 3u).xyz;
    let ph = n2 + m2 * (jp - j2);
    let face = e1.y * graze + crop + (1.0 - graze) * (0.35 * neck - 0.06 * d.alarm) + idle * 0.05 * sin(d.t * 0.53 + d.ph * 2.0);
    let mh = bz_ry(look) * bz_rx(face);
    if (b == 4u) { return Limb(mh, jp, ph); }
    if (b == 5u) {
        // chewing: the cud when it rests, the grass between bites
        let jj = bz_j(k, 4u).xyz;
        let chew = (1.0 - d.alarm) * (1.0 - e2.w) * smoothstep(-0.2, 0.3, sin(d.t * 0.21 + d.ph)) * (0.5 + 0.5 * sin(d.t * 8.5 + d.ph));
        let pant = e2.w * g.run * 0.14;
        return Limb(mh * bz_rx(0.07 * chew + pant), jj, ph + mh * (jj - jp));
    }
    // ears: forward in alarm, laid back at a run, flicked one at a time
    let sx = select(1.0, -1.0, b == 9u);
    let je = bz_j(k, 7u).xyz * vec3f(sx, 1.0, 1.0);
    let q = d.t * 0.8 + d.ph * 4.0 + sx * 1.7;
    let flick = smoothstep(0.93, 1.0, sin(q)) * sin(d.t * 21.0) * (1.0 - g.run);
    let back = -0.75 * g.run - 0.35 * d.creep + 0.16 * d.alarm * (1.0 - g.run);
    let turn = sx * (0.35 * sin(d.t * 0.7 + d.ph * 2.0 + sx) * (1.0 - d.alarm) - 0.35 * d.alarm);
    return Limb(mh * bz_ry(turn + 0.5 * flick) * bz_rx(back + 0.25 * flick), je, ph + mh * (je - jp));
}
// how high a stotting animal hangs, 0..1, over a stride of its bounds
fn bz_hop(x: f32) -> f32 {
    let u = clamp((fract(x) - 0.24) / 0.76, 0.0, 1.0);
    return 4.0 * u * (1.0 - u);
}
fn select_limb(a: Limb, b: Limb, second: bool) -> Limb { if (second) { return b; } return a; }
struct Skinned { p: vec3f, n: vec3f };
// A vertex at rest (p, n) moved with its two bones (packed by beasts.rs pack_bones).
fn bz_skin(p: vec3f, n: vec3f, bones: u32, d: Doing) -> Skinned {
    let a = bones & 31u;
    let b = (bones >> 5u) & 31u;
    let w = f32((bones >> 10u) & 255u) / 255.0;
    let la = bz_bone(a, d);
    var o: Skinned;
    o.p = bz_at(la, p);
    o.n = la.r * n;
    if (b != a && w > 0.0) {
        let lb = bz_bone(b, d);
        o.p = mix(o.p, bz_at(lb, p), w);
        o.n = normalize(mix(o.n, lb.r * n, w));
    }
    return o;
}
// </beasts>

// What a large animal is doing and where, worked out afresh from the clock and its own seed (tile frame).
struct Moving { off: vec3f, a: f32, size: f32, here: f32, gone: f32, dead: f32, d: Doing };
// The rests of the herds: each lies up for a while and gets up to feed, together, most in the middle of the day and
// at night, fewest at dawn and dusk. x how far the rest has gone (0..1, below 0: not one), y its number.
const BZ_BOUT: f32 = 420.0;
fn gz_rest(ipos: vec3f, t: f32, sun_h: f32) -> vec2f {
    let hc = u32(i32(floor(ipos.x / 64.0)) + 4096) * 71u + u32(i32(floor(ipos.z / 64.0)) + 4096) * 6151u;
    let q = t / BZ_BOUT + rand_u(hc);
    let k = u32(i32(floor(q)) & 0xffff);
    let still = max(smoothstep(0.45, 0.75, sun_h), smoothstep(-0.10, -0.25, sun_h));
    if (rand_u(hc * 7u + k * 977u) > mix(0.12, 0.62, still)) { return vec2f(-1.0, 0.0); }
    return vec2f(fract(q), f32(k & 255u));
}
// where an animal feeds at the k-th step of its wandering: a spot a metre or two off, or, while its herd rests, one
// place of its own
fn gz_spot(sid: u32, k: u32, tk: f32, ipos: vec3f, sun_h: f32) -> vec2f {
    let r = gz_rest(ipos, tk, sun_h);
    if (r.x >= 0.0) { return fa_pt(sid, 9000u + u32(r.y)).xz * 1.6; }
    return fa_pt(sid, k).xz * 1.6;
}
fn gz_way(a: vec2f, b: vec2f, alt: vec2f) -> vec2f {
    let e = b - a;
    let l = length(e);
    return select(alt, e / max(l, 1e-4), l > 0.02);
}
fn gz_moving(ipos: vec3f, packed: u32, sid: u32, scale: f32, d: f32, cam: vec3f, trot: mat3x3f, fp: FlightPose, pl: vec4f, sun_h: f32) -> Moving {
    var o: Moving;
    let kind = (packed >> 15u) & 15u;
    let hunter = kind >= 11u;
    let fl = fp.face;
    let fv = fp.run;
    let t = G.cam_pos.w;
    let r1 = rand_u(sid * 61u + 7u);
    let r2 = rand_u(sid * 67u + 3u);
    let ph = r1 * 6.2831853;
    let sw = pl.x;
    let dry = smoothstep(0.1, 0.7, pl.z);
    o.here = 1.0;
    o.size = scale;
    // Spring: some herds have young at heel (fauna.rs `young` puts each at an adult's side and marks it in its
    // position's y). It comes in with the births in spring, small, and grows through the summer and the autumn;
    // from late winter until the next spring's births it is not about
    if (!hunter && (bitcast<u32>(ipos.y) & 1u) == 1u) {
        o.here = smoothstep(0.15, 0.45, sw) * (1.0 - smoothstep(3.45, 3.85, sw));
        o.size *= mix(0.45, 0.9, smoothstep(0.3, 3.2, sw));
    }
    // the dry season of the tropics: the savanna's herds draw in to the water. Herds away from it leave, those
    // by it stay, and more come in to it (fauna.rs marks which a herd is in its position's z: 0 away, 1 by the
    // water, 2 come in for the dry season only)
    if (kind == 1u || kind == 5u || kind == 6u) {
        let wf = bitcast<u32>(ipos.z) & 3u;
        if (wf == 0u) { o.here *= 1.0 - 0.75 * dry; } else if (wf == 2u) { o.here *= dry; }
    }
    // how the ground lies under it (fauna.rs `sloped`: rise to a metre along the tile's x and z)
    var slope = (vec2f(f32((bitcast<u32>(ipos.x) >> 1u) & 63u), f32((bitcast<u32>(ipos.z) >> 2u) & 63u)) - 32.0) * 0.02;
    let hb = (packed >> 19u) & 127u;
    // it wanders as it feeds: a new spot a metre or two off every 15 to 30 s, reached in a few unhurried steps
    let P = 15.0 + 15.0 * r2;
    let wq = t / P + ph;
    let wi = floor(wq);
    let wk = u32(wi);
    let wf = fract(wq);
    let t0 = (wi - ph) * P;
    var wa = vec2f(0.0);
    var wb = vec2f(0.0);
    var wc = vec2f(0.0);
    if (!hunter) {
        wa = gz_spot(sid, wk, t0, ipos, sun_h);
        wb = gz_spot(sid, wk + 1u, t0 + P, ipos, sun_h);
        wc = gz_spot(sid, wk + 2u, t0 + 2.0 * P, ipos, sun_h);
    }
    let own = fa_dir(ph * 3.0);
    let u = clamp(wf / 0.24, 0.0, 1.0);
    let wl = length(wb - wa);
    let wm = u * u * (3.0 - 2.0 * u);
    var off = mix(wa, wb, wm);
    var dist = wl * wm;
    var speed = wl * 6.0 * u * (1.0 - u) / (0.24 * P);
    let da = gz_way(wa, wb, own);
    o.a = fa_head(mix(da, gz_way(wb, wc, da) + vec2f(1e-4, 0.0), smoothstep(0.80, 1.0, wf)));
    // grazing, then a look round; lying up with its herd, chewing the cud
    var graze = smoothstep(-0.15, 0.15, sin(t * 0.09 + ph) + (r2 - 0.5) * 1.2);
    if (kind == 2u || kind == 6u || kind == 8u) { graze = max(graze, step(0.3, r1)); }
    var lie = 0.0;
    let rs = gz_rest(ipos, t, sun_h);
    if (!hunter && rs.x >= 0.0 && rand_u(sid * 37u + u32(rs.y)) < 0.8) {
        let ts = rs.x * BZ_BOUT - 12.0 * r2;
        lie = smoothstep(62.0, 65.5, ts) * (1.0 - smoothstep(-50.0, -46.0, ts - BZ_BOUT));
    }
    // the player: heads come up and turn to watch; nearer, the animal is startled. It freezes for a moment with its
    // head up, wheels round and runs (a deer with its white tail raised), gathering speed over a few strides,
    // slows and stops a fair way off; antelope keep a wider distance in the open; bison only trot off a little;
    // hunters keep well clear. How far it has got, how fast it is going and which way it faces come from
    // gz_flight (worked out from where the player has walked and when), so the flight runs at the animal's own pace
    // however fast the player comes on. It stays off while the player is about, then turns and comes back at a walk.
    let aw = fa_away(ipos, cam);
    let wr = gz_wary(kind);
    var al = max(smoothstep(wr.x + 18.0, wr.x + 4.0, d), fl.w);
    var fled = fl.z;
    var face = fl.xy;
    var hunting = 0.0;
    var feed = 0.0;
    var rise = 0.0;
    var hm = vec2f(0.0);
    let prey = !hunter && (bitcast<u32>(ipos.x) & 1u) == 1u;
    if (hb != 0u) {
        // a hunt: the hunters creep up and (if it comes to it) dash in; their herd looks up, then bolts away from
        // them, and drifts back once they have gone back to where they lie up
        let hu = gz_hunt(hb, t);
        let kl = gz_kill(hb, t, hu.y);
        let ho = gz_hunt_off(hb);
        let hd = normalize(ho);
        let dt_u = 0.25 / hu.z;
        var hv = 0.0;
        var hs = 0.0;
        if (hunter) {
            let s0 = gz_stalk(hu.x, hu.y, kl.x);
            hm = -ho * s0;
            hs = length(ho) * s0;
            rise = gz_rise(packed) * s0;
            hv = (hs - length(ho) * gz_stalk(hu.x - dt_u, hu.y, kl.x)) / 0.25;
            // (creeping, the body low and the head forward; facing the herd at rest; crouched over a kill; lying up
            // in the shade until the next)
            feed = gz_feed(hu.x, kl.x);
            hunting = max(smoothstep(0.2, 0.25, hu.x) * (1.0 - smoothstep(0.58, 0.6, hu.x)), 0.5 * feed);
            face = mix(face, select(hd, -hd, hv >= 0.0), step(0.02, abs(hv)) * (1.0 - fled));
            if (abs(hv) < 0.02) { o.a = fa_head(fa_rot2(-hd, (r1 - 0.5) * 1.6)); }
            lie = smoothstep(0.012, 0.032, hu.x) * (1.0 - smoothstep(0.17, 0.185, hu.x)) * step(0.2, r2);
        } else if (prey && kl.x > 0.5) {
            // the straggler, run down: it bolts the way the herd does but the hunters reach it a little past the
            // herd's middle, where it goes down and lies until they leave, then fades (and is back in the herd,
            // fading in, as the next cycle starts)
            let fr = 0.3 * length(ho);
            let v0 = smoothstep(0.598, 0.645, hu.x);
            hm = -hd * fr * v0;
            hs = fr * v0;
            rise = gz_rise(packed) * (fr / 45.0) * v0;
            hv = fr * (v0 - smoothstep(0.598, 0.645, hu.x - dt_u)) / 0.25;
            al = max(al, smoothstep(0.50, 0.58, hu.x));
            face = mix(face, -hd, step(0.02, abs(hv)) * (1.0 - fled));
            o.dead = smoothstep(0.638, 0.668, hu.x);
            o.gone = max(o.gone, smoothstep(0.86, 0.90, hu.x));
        } else {
            let hj = fa_rot2(-hd, (r2 - 0.5) * 0.56);
            let b0 = gz_bolt(hu.x, hu.y, kl.x);
            hm = hj * 45.0 * b0;
            hs = 45.0 * b0;
            rise = gz_rise(packed) * b0;
            hv = 45.0 * (b0 - gz_bolt(hu.x - dt_u, hu.y, kl.x)) / 0.25;
            al = max(al, smoothstep(0.50, 0.58, hu.x) * (1.0 - smoothstep(mix(0.78, 0.92, kl.x), mix(0.86, 0.98, kl.x), hu.x)));
            face = mix(face, select(-hj, hj, hv >= 0.0), step(0.02, abs(hv)) * (1.0 - fled));
        }
        if (prey) { o.gone = max(o.gone, kl.y * (1.0 - smoothstep(0.0, 0.04, hu.x))); }
        if (abs(hv) > 0.04) {
            speed = abs(hv);
            dist = select(-hs, hs, hv >= 0.0);
            fled = max(fled, step(0.1, abs(hv)));
        }
    }
    let out = clamp(fv.z / wr.z, 0.0, 1.0);
    if (abs(fv.w) > 0.04) {
        speed = abs(fv.w);
        dist = select(-fv.z, fv.z, fv.w >= 0.0);
    } else {
        // (startled it stands stock still)
        speed *= 1.0 - max(fled, fl.w);
    }
    // (deer, small deer and hunters slip out of sight into cover; the herds of the open stay in view)
    if (kind == 0u || kind == 3u || kind == 4u || hunter) { o.gone = max(o.gone, smoothstep(0.7, 1.0, out)); }
    // (off where it ran to, once over its fright, it puts its head down again)
    let settled = step(0.999, out) * (1.0 - smoothstep(0.0, 0.3, abs(fv.w))) * (1.0 - fl.w);
    lie *= 1.0 - max(al, fled);
    graze *= (1.0 - max(al, fled * (1.0 - settled))) * (1.0 - lie);
    if (hunter) { graze = feed * (0.75 + 0.25 * sin(t * 1.3 + ph)); }
    o.a = fa_head(normalize(mix(fa_dir(o.a), face, fled) + face * 1e-3));
    let flat = off * (1.0 - fled) + fv.xy * fv.z;
    // (over the slope it stands on; that levels off with distance, as hills do)
    var up = rise + dot(slope, flat) / (1.0 + length(flat) / 40.0);
    // One that has gone further than a few steps from its place treads on the ground as it is there: over humps and
    // through hollows, its body and feet at the slope of the spot.
    var steady = 1.0 - fled * 0.5;
    let gone = length(flat + hm);
    if (gone > 1.5) {
        let r0 = trot * (ipos - cam) + G.cam_pos.xyz;
        let r1 = r0 + trot * vec3f(flat.x + hm.x, 0.0, flat.y + hm.y);
        let g0 = hg_at(r0.xz);
        let g1 = hg_at(r1.xz);
        let w = min(g0.w, g1.w) * smoothstep(1.5, 4.0, gone);
        // (the map is a little smoother than the ground: near its place it goes by the height it was set down at)
        up = mix(up, g1.x - r1.y - (g0.x - r0.y) * (1.0 - smoothstep(4.0, 14.0, gone)), w);
        let g = vec3f(g1.y, 0.0, g1.z) * trot;
        slope = mix(slope, clamp(g.xz, vec2f(-0.62), vec2f(0.62)), w);
        steady = mix(steady, 1.0, w);
    }
    o.off = vec3f(flat.x + hm.x, up, flat.y + hm.y);
    var look = clamp(wrap_pi(fa_head(-aw) - o.a), -1.3, 1.3) * al * (1.0 - smoothstep(1.0, 3.0, speed));
    look += (1.0 - al) * 0.6 * sin(t * 0.23 + ph * 3.0) * smoothstep(-0.2, 0.4, sin(t * 0.11 + ph * 5.0));
    let k = o.size;
    o.d.kind = kind;
    o.d.dist = dist / k;
    o.d.speed = speed;
    o.d.graze = graze;
    o.d.alarm = al * (1.0 - o.dead);
    o.d.look = look * (1.0 - o.dead);
    o.d.creep = hunting;
    o.d.lie = lie;
    // (gazelles stot: about half, for the first seconds of a flight)
    o.d.stot = select(0.0, smoothstep(0.02, 0.10, out) * (1.0 - smoothstep(0.55, 0.75, out)), kind == 1u && r1 > 0.5 && fv.w > 0.0);
    let h2 = fa_dir(o.a);
    o.d.slope = vec2f(dot(slope, vec2f(h2.y, -h2.x)), dot(slope, h2)) * steady;
    o.d.t = t;
    o.d.ph = ph;
    return o;
}

// (vertices of `beasts.rs`; bits: pack_bones, pack_hair)
fn beast_vs(v: VIn, ipos: vec3f, packed: u32, sid: u32, arch: Arch, trot: mat3x3f, cam_l: vec3f, d: f32, scale: f32, is_shadow: bool, ax: TileAux) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, 2.0, 1.0); // (nothing, unless it is seen)
    o.rel = vec3f(0.0);
    o.normal = vec3f(0.0, 1.0, 0.0);
    o.color = vec3f(0.0);
    o.uv = vec2f(0.0);
    o.mat = MAT_BEAST | (64u << 8u);
    o.ao = f32((v.flags >> 8u) & 0xffu) / 255.0;
    o.fade = 1.0;
    o.seed = sid;
    o.opos = v.pos;
    o.onormal = v.normal.xyz;
    o.dither = vec2f(-1.0, 2.0);
    o.basis = vec3f(1.0, 0.0, 0.0);
    o.imp = vec4f(0.0);
    o.imp_r = vec2f(0.0, -1.0);
    o.sea = vec4f(0.0);
    let bits = u32(v.uv.y + 0.5);
    let region = bits & 7u;
    let part = (bits >> 3u) & 7u;
    let fur0 = f32((bits >> 6u) & 255u) / 255.0;
    let shell = f32(bits >> 14u) / 7.0;
    let kind = (packed >> 15u) & 15u;
    // the fur's shells stand out only close by, and cast no shadow of their own
    let ds = veg_lod_ds(length(ipos - cam_l + vec3f(0.0, arch.bound.x * scale, 0.0)), scale, sid, arch.thin.zw);
    let near = 1.0 - smoothstep(BZ_FUR * 0.65, BZ_FUR, ds);
    if (shell > 0.0 && (is_shadow || near <= 0.0 || G.style.x > 0.5)) { return o; }
    let young = kind < 11u && (bitcast<u32>(ipos.y) & 1u) == 1u;
    // the season of the animal's own place, as in fauna_vs
    var pl = vec4f(G.season.x, G.season_c.y, G.season_c.x, 1.0 - smoothstep(0.30, 0.45, G.season_c.w));
    if (ax.c.z > 0.0) {
        let tp = ax.c.x + ax.c.y * ipos.y;
        season_set(ax.c.w, tp);
        pl = vec4f(g_sea.x, winter_snow(g_sea_winter, tp, ax.c.z - 1.0), g_sea_dry * tropical_dry_share(ax.c.z - 1.0), 1.0 - smoothstep(0.30, 0.45, tp));
    }
    let sw = pl.x;
    // who wears antlers and horns: four stags in ten, most caribou of either sex; every bison, gnu and goat; most
    // gazelles. Deer cast theirs in late winter and grow them again from spring to the end of summer.
    var p = v.pos;
    let poll = bz_j(kind, 3u).xyz;
    let horned = rand_u(sid * 97u + 1u);
    if (region == BZ_ANTLER) {
        let share = select(select(0.45, 0.4, kind == 0u), 0.85, kind == 9u);
        if (young || horned > share || sw > 3.3 || sw < 0.25) { return o; }
        p = poll + (p - poll) * mix(0.35, 1.0, smoothstep(0.25, 1.35, sw));
    }
    if (region == BZ_HORN) {
        if (kind == 1u && horned > 0.85) { return o; }
        if (young) { p = poll + (p - poll) * 0.62; }
    }
    let sun_h = dot(G.sun_true.xyz, trot[1]);
    let fp = gz_flight(ipos, cam_l, trot, kind, sid);
    let mv = gz_moving(ipos, packed, sid, scale, d, cam_l, trot, fp, pl, sun_h);
    let far = arch.lod_d.w;
    let fade = clamp((mv.here * 1.2 - rand_u(sid * 71u + 9u)) * 6.0, 0.0, 1.0) * (1.0 - smoothstep(far * 0.8, far, d)) * (1.0 - mv.gone);
    if (fade <= 0.0) { return o; }
    // (the winter coat of cold country: longer, greyer and paler)
    let winter = smoothstep(2.3, 2.7, sw) * (1.0 - smoothstep(3.6, 3.95, sw));
    let wcoat = winter * pl.w * select(0.0, 1.0, kind == 0u || kind == 2u || kind == 3u || kind == 8u || kind == 9u || kind == 10u || kind == 11u);
    let bones = u32(v.uv.x + 0.5);
    // the young have big heads for their size
    if (young) {
        let hs = select(0.0, 1.0 - f32((bones >> 10u) & 255u) / 255.0, bz_headed(bones & 31u)) + select(0.0, f32((bones >> 10u) & 255u) / 255.0, bz_headed((bones >> 5u) & 31u));
        p = poll + (p - poll) * (1.0 + 0.16 * hs);
    }
    // hair: laid back along the body, its outer end drooping
    let len = fur0 * 0.128 * (1.0 + 0.5 * wcoat);
    let nn = v.normal.xyz;
    if (shell > 0.0) {
        let lay = vec3f(0.0, -0.75, -0.65);
        let comb = normalize(lay - nn * dot(lay, nn) + vec3f(1e-4, 0.0, 0.0));
        p += (nn * shell * mix(0.62, 0.35, smoothstep(0.02, 0.07, len)) + comb * shell * shell * 0.75) * len * near;
    } else if (len > 0.012) {
        // (farther off the coat's own thickness is in the mesh)
        p += nn * len * 0.32 * (1.0 - near);
    }
    // (its shadow is cast by a coarser level: a little slimmer than the one drawn, or it would blotch its own coat)
    if (is_shadow) { p -= nn * select(0.022, 0.006, (bones & 31u) >= 10u || region != BZ_HAIR); }
    // it breathes
    let ba = bones & 31u;
    if (ba <= 1u) { p += nn * vec3f(1.0, 0.4, 0.0) * 0.0035 * sin(mv.d.t * mix(1.5, 5.0, max(mv.d.alarm, smoothstep(2.0, 5.0, mv.d.speed))) + mv.d.ph); }
    let sk = bz_skin(p, nn, bones, mv.d);
    var q = sk.p;
    var n = sk.n;
    if (mv.dead > 0.0) {
        // (the prey, down: rolled onto its side, the legs out)
        let H = bz_j(kind, 21u).x;
        let hc = vec3f(0.0, 0.68 * H, 0.0);
        q = fa_rz(q - hc, 1.45 * mv.dead) + hc - vec3f(0.0, 0.53 * H * mv.dead, 0.0);
        n = fa_rz(n, 1.45 * mv.dead);
    }
    let lp = fa_ry(q, mv.a) * mv.size + mv.off;
    let rel = trot * (ipos + lp - cam_l);
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = trot * fa_ry(n, mv.a);
    o.fade = fade;
    // every one a little lighter or darker, greyer or redder than its neighbour
    let tone = 0.86 + 0.26 * rand_u(sid * 3u + 1u);
    if (kind == 5u && region != BZ_EYE) {
        // a zebra: how much coat, and the phase of its stripes (beasts.rs coat)
        o.color = vec3f(v.color.r, (floor(v.color.g * 255.0 + 0.5) * 256.0 + floor(v.color.b * 255.0 + 0.5)) / 65535.0 * 60.0 - 30.0, tone);
    } else {
        var c = v.color.rgb;
        if (region == BZ_HAIR || region == BZ_EAR) {
            let g = dot(c, vec3f(0.3, 0.5, 0.2));
            c = mix(c, vec3f(g) * vec3f(1.30, 1.27, 1.20) + 0.04, 0.45 * wcoat);
            c = mix(c, vec3f(g) * vec3f(1.12, 1.0, 0.92), (rand_u(sid * 5u + 2u) - 0.35) * 0.35);
        }
        o.color = pow(max(c, vec3f(0.0)), vec3f(2.2)) * tone;
    }
    o.uv = vec2f(shell, fur0);
    o.imp = vec4f(f32(region), f32(part), f32(kind), near * step(0.0045, len));
    if (is_shadow) { o.opos = trot * lp; }
    if (!is_shadow) {
        // each level cross-fades into the next, as those of plants do (the culler draws both inside the band)
        let l = (v.flags >> 16u) & 0xfu;
        if (l < 3u) { let x = smoothstep(BZ_LOD[l] * LOD_BAND, BZ_LOD[l], ds); o.dither.x = select(x, -1.0, x <= 0.0); }
        if (l > 0u) { let x = smoothstep(BZ_LOD[l - 1u] * LOD_BAND, BZ_LOD[l - 1u], ds); o.dither.y = select(x, 2.0, x >= 1.0); }
    }
    return o;
}
fn bz_headed(b: u32) -> bool { return b == 4u || b == 5u || b == 8u || b == 9u; }

// The hairs of a shell, on the skin at rest: x the height of the hair that grows here (0..1), y its own tone. The
// strands are longer than they are wide, along the way the coat lies.
fn bz_strand(q: vec3f, n: vec3f, k: f32) -> vec2f {
    let a = abs(n);
    var c = vec2f(q.x, q.z * 0.40);
    if (a.x >= a.y && a.x >= a.z) { c = vec2f(q.y * 0.62 - q.z * 0.45, (q.z + q.y) * 0.36); }
    else if (a.z > a.y) { c = vec2f(q.x, q.y * 0.40); }
    c *= k;
    let g = floor(c);
    let f = fract(c) - 0.5;
    let h = hashf(i32(g.x), i32(g.y), 41u);
    let j = hashf(i32(g.x), i32(g.y), 43u) * 0.4 - 0.2;
    // (thinning from root to tip)
    let r = length(vec2f(f.x + j, f.y * 0.7));
    return vec2f((0.35 + 0.65 * h) * (1.0 - smoothstep(0.12, 0.62, r) * 0.75), hashf(i32(g.x), i32(g.y), 47u));
}

// The coat, the horn, the hoof, the wet nose and the eye of a large animal.
fn beast_material(i: VOut, m: ptr<function, VegMaterial>) {
    let region = u32(i.imp.x + 0.5);
    let kind = u32(i.imp.z + 0.5);
    let dist = length(i.rel);
    let view = -i.rel / max(dist, 1e-3);
    let q = i.opos;
    let fine = 1.0 - smoothstep(4.0, 14.0, dist);
    if (region == BZ_EYE) {
        // iris and pupil by the angle from the eye's axis (uv.y, half turns); the wet ball mirrors the sky
        let th = i.uv.y * 3.14159265;
        let hunter = kind >= 11u;
        let pupil = smoothstep(select(0.52, 0.27, hunter), select(0.40, 0.21, hunter), th);
        var c = mix((*m).albedo, vec3f(0.006), pupil);
        c = mix(c, vec3f(0.010, 0.007, 0.005), smoothstep(select(0.75, 0.66, hunter), select(0.90, 0.78, hunter), th));
        (*m).albedo = c;
        (*m).roughness = 0.07;
        (*m).ao = 1.0;
        return;
    }
    if (kind == 5u) {
        // a zebra's stripes: their edges as sharp as a pixel, and the grey they average to beyond that
        let w = max(fwidth(i.color.g), 1e-4);
        let st = smoothstep(-0.10 - w, 0.10 + w, sin(i.color.g * 6.2831853) * 0.35 + 0.02 + (1.0 - i.color.r) * 0.9);
        let mean = mix(st, 0.52, smoothstep(0.30, 0.75, w));
        let coat = smoothstep(0.32, 0.45, i.color.r);
        (*m).albedo = mix(vec3f(0.012, 0.010, 0.009), mix(vec3f(0.016, 0.013, 0.011), vec3f(0.70, 0.66, 0.58), mean), coat) * i.color.b;
    }
    if (region == BZ_HOOF || region == BZ_HORN || region == BZ_ANTLER) {
        let g = vnoise_d(vec2f(q.x + q.z, q.y * 0.25) * 260.0, 31u);
        let b = vnoise_d(q.xy * 45.0 + q.zz * 31.0, 32u);
        (*m).albedo *= 1.0 + fine * 0.35 * g.x + 0.25 * b.x;
        (*m).normal = normalize((*m).normal + fine * 0.10 * vec3f(g.y, 0.0, g.y));
        (*m).roughness = select(0.42, 0.62, region == BZ_ANTLER);
        return;
    }
    if (region == BZ_NOSE) {
        let g = vnoise_d(q.xy * 420.0 + q.zz * 300.0, 33u);
        (*m).normal = normalize((*m).normal + fine * 0.22 * g.yzy);
        (*m).roughness = 0.26;
        return;
    }
    // hair. Close by each strand is there, dark at the root and catching the light at its end; farther off the
    // same coat is a grain that follows the lie of the hair, then only its tone
    let near = i.imp.w;
    let len = i.uv.y;
    let g1 = vnoise_d(vec2f(q.y * 0.8 - q.z * 0.5, q.z + q.y) * vec2f(190.0, 42.0) + q.xx * 120.0, 34u);
    let g2 = vnoise_d(vec2f(q.y - q.z * 0.4, q.z + q.x) * vec2f(38.0, 17.0), 35u);
    let clump = smoothstep(0.10, 0.45, len);
    let mid = 1.0 - smoothstep(18.0, 60.0, dist);
    (*m).albedo *= 1.0 + fine * 0.22 * g1.x + mid * mix(0.10, 0.34, clump) * g2.x;
    (*m).normal = normalize((*m).normal + mid * mix(0.05, 0.22, clump) * vec3f(g2.z, g2.y, g2.z) + fine * 0.10 * vec3f(g1.y, g1.y, g1.z));
    // Long hair (a bison's cape, a mane, a musk-ox's skirt) hangs in locks a finger wide: pale worn ends over dark roots,
    // felted together in places
    if (clump > 0.0) {
        let own_l = f32(i.seed % 61u);
        let wave = vnoise_d(vec2f(q.y * 9.0, (q.z + q.x) * 6.0 + own_l), 38u);
        let l1 = vnoise_d(vec2f((q.z + 0.8 * q.x) * 30.0 + 1.6 * wave.x + own_l, q.y * 7.5), 39u);
        let l2 = vnoise_d(vec2f((q.z + 0.8 * q.x) * 71.0 + 2.2 * wave.x, q.y * 15.0 - own_l), 40u);
        let far_l = clump * (1.0 - smoothstep(25.0, 70.0, dist));
        let lock = smoothstep(-0.55, 0.60, l1.x * 0.7 + l2.x * 0.45 + wave.x * 0.25);
        (*m).albedo *= mix(vec3f(1.0), mix(vec3f(0.34, 0.31, 0.29), vec3f(1.25, 1.14, 1.02), lock), far_l);
        (*m).ao *= mix(1.0, mix(0.62, 1.0, lock), far_l);
        (*m).normal = normalize((*m).normal - far_l * vec3f(0.30 * l1.y + 0.16 * l2.y, 0.14 * l1.z, 0.36 * l1.y + 0.20 * l2.y));
    }
    // No coat is one paint: it is worn and bleached in patches a hand across, dusty where the animal lies and wades,
    // and the muscles and ribs under a short coat catch the light
    let own = f32(i.seed % 83u);
    let blot = vnoise_d(vec2f(q.z * 7.0 + own, q.y * 9.0 + q.x * 5.0), 36u);
    let worn = vnoise_d(vec2f(q.z * 2.3 - own, q.y * 3.1 + q.x * 2.0), 37u);
    let grey = dot((*m).albedo, vec3f(0.3, 0.6, 0.1));
    (*m).albedo = mix((*m).albedo, vec3f(1.06, 1.0, 0.92) * grey, 0.16 + 0.12 * worn.x) * (1.0 + mid * 0.13 * blot.x + 0.10 * worn.x);
    let dusty = (1.0 - smoothstep(0.05, 0.42, q.y + 0.10 * blot.x)) * 0.34;
    (*m).albedo = mix((*m).albedo, mix((*m).albedo, vec3f(0.135, 0.105, 0.072), 0.7), dusty);
    (*m).normal = normalize((*m).normal + mid * (1.0 - clump) * 0.11 * vec3f(0.0, blot.z, blot.y));
    if (near > 0.0) {
        let s = bz_strand(q, i.onormal, mix(430.0, 260.0, clump));
        let h = i.uv.x;
        (*m).albedo *= mix(1.0, mix(0.42, 1.22, smoothstep(0.0, 0.85, h)) * (0.78 + 0.44 * s.y), near);
        (*m).ao = mix((*m).ao, (*m).ao * mix(0.55, 1.0, h), near);
    }
    // the light that comes round through the ends of the hair
    let rim = pow(1.0 - clamp(dot((*m).normal, view), 0.0, 1.0), 3.0);
    (*m).albedo *= 1.0 + 0.55 * rim * (0.4 + clump);
    (*m).roughness = mix(0.62, 0.86, clump);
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
    let rk = vec3f(1.20, 1.12, 1.12) * w.x + vec3f(1.42, 1.37, 1.22) * w.y + vec3f(1.27, 0.85, 0.55) * w.z + vec3f(0.17, 0.18, 0.21) * w.w;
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
    if (kind > 3u && kind != 5u) { return o; }
    let j = vec3f(rand_u(sid * 31u + 1u), rand_u(sid * 37u + 2u), rand_u(sid * 41u + 3u));
    let d = q - vec3f(0.0, c, 0.0);
    let l = length(d);
    if (l < 1e-5) { return o; }
    let u = d / l;
    var rr: f32;
    var nt: vec3f;
    var half_h: f32;
    var k = 0.8;
    if (kind == 5u) {
        // worn by a river: a flattened egg, blunter at one end
        let e = r * vec3f(0.74 + 0.14 * j.x, 0.46 + 0.12 * j.y, 0.62 + 0.14 * j.z);
        let a = pow(abs(u) / e + vec3f(1e-6), vec3f(2.5));
        rr = pow(a.x + a.y + a.z, -1.0 / 2.5) * (0.97 + 0.07 * u.x * u.z + 0.06 * sin(3.1 * u.x + 6.0 * j.y) * sin(2.7 * u.z + 2.0 * u.y + 6.0 * j.z));
        nt = normalize(sign(u) * pow(abs(u) / e + vec3f(1e-6), vec3f(1.5)) / e);
        half_h = e.y;
        k = 0.92;
    } else if (kind == 3u) {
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
        var pw = 2.8;
        if (kind == 1u) { e = r * vec3f(0.74 + 0.16 * j.x, 0.50 + 0.12 * j.y, 0.60 + 0.15 * j.z); pw = 5.0; }
        if (kind == 2u) { e = r * vec3f(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z); pw = 4.0; }
        let a = pow(abs(u) / e + vec3f(1e-6), vec3f(pw));
        rr = 1.0 / pow(a.x + a.y + a.z, 1.0 / pw);
        let pt = u * rr;
        nt = normalize(sign(pt) * pow(abs(pt) / e + vec3f(1e-6), vec3f(pw - 1.0)) / e);
        // Faces struck off it: every stone has seven of its own, larger on the harder rocks. (Without them all the
        // stones of a hillside were the same smooth pillow.)
        for (var f = 0u; f < 7u; f++) {
            let fj = vec3f(rand_u(sid * 43u + 5u * f + 7u), rand_u(sid * 47u + 7u * f + 11u), rand_u(sid * 53u + 3u * f + 13u));
            let th = (f32(f) + 0.8 * fj.x) * 2.3999632;
            let fy = -0.15 + 1.1 * fj.y;
            let nf = vec3f(cos(th) * sqrt(1.0 - fy * fy), fy, sin(th) * sqrt(1.0 - fy * fy));
            let reach = dot(u, nf);
            if (reach > 0.05) {
                let t = length(e * nf) * (0.70 + 0.26 * fj.z) / reach;
                if (t < rr) { rr = t; nt = nf; }
            }
        }
        k = 0.88;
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
    if (mat == MAT_BEAST) { return beast_vs(v, inst.pos, inst.packed, sid, arch, trot, cam_l, d, base_scale, is_shadow, tile_aux[id / TILE_CAP]); }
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
    // (a river's stones have an odd heading: Instance::worn in forest.rs)
    let in_river = (ai == 19u || ai == 28u) && (inst.packed & 0x40u) != 0u;
    if (mat == MAT_TRIPLANAR && (ai == 19u || ai == 20u || ai == 59u || ai == 60u)) {
        let ax = tile_aux[id / TILE_CAP];
        stone_k = select(rock_pick(ax.a.w, ax.b.w, sid), 5u, in_river);
        let rs = rock_shape(vp, vn, stone_k, arch.bound.x, arch.bound.y, sid);
        vp = rs.p;
        vn = rs.n;
    }
    // Pebbles of cold country are split by frost, not worn round: flatter, and bedded deeper in the snow or gravel. (Their faces
    // are struck in veg_material.)
    var frost = 0.0;
    var chip = 0.0;
    if (mat == MAT_TRIPLANAR && ai == 28u && !in_river) {
        let ax = tile_aux[id / TILE_CAP];
        if (ax.c.z > 0.0) { frost = 1.0 - smoothstep(0.30, 0.45, ax.c.x + ax.c.y * inst.pos.y); }
        // (and in the dry they are chips of the rock they lie on, split by heat: no water has rolled them)
        chip = smoothstep(0.30, 0.50, ax.a.x + ax.a.y * inst.pos.x + ax.a.z * inst.pos.z);
        frost = max(frost, chip);
        // (a few are slabs as long as a forearm, most are crumbs; some lie flat as tiles)
        let big = rand_u(sid * 89u + 13u);
        vp *= 1.0 + 1.3 * chip * big * big * big * big;
        vp.y *= 1.0 - 0.40 * chip * rand_u(sid * 97u + u32(v.uv.x * 16.0 + 0.5) * 131u);
        vp = vec3f(vp.x * (1.0 + 0.25 * frost), vp.y * (1.0 - 0.35 * frost) - 0.007 * frost, vp.z);
    }
    // (a moss cushion is a flat pad, not a bun)
    if (mat == MAT_TRIPLANAR && ai == 29u) { vp.y *= 0.28 + 0.27 * rand_u(sid * 43u + 3u); }
    if (mat == MAT_LEAF && ((v.flags >> 20u) & 0xffu) == 8u) {
        // tufts of tall grass and bunch grass: no two alike. One stands narrow, the next has fallen open or is combed over to
        // one side, one is half as tall as its neighbour.
        let ta = rand_u(sid * 53u + 1u) * 6.2831853;
        let tb = rand_u(sid * 59u + 3u);
        let tc = rand_u(sid * 61u + 7u);
        let ty = clamp(vp.y * 1.6, 0.0, 1.3);
        let open = mix(0.50, 1.45, tc * tc);
        vp = vec3f(vp.x * open * mix(0.7, 1.2, tb), vp.y * mix(0.62, 1.22, rand_u(sid * 67u + 5u)) * (1.0 - 0.28 * tb * tb * ty), vp.z * open);
        vp += vec3f(cos(ta), 0.0, sin(ta)) * (0.42 * tb * tb * ty * ty);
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
    if (frost > 0.0) {
        // (its faces are struck off the round mesh: the same ones veg_material lights it by)
        let own = sid * 61u + u32(v.uv.x * 16.0 + 0.5) * 7919u;
        let fc = split_face(own, normalize(trot * n));
        rp -= n * (v.uv.y * scale * frost * clamp(1.0 - 1.0 / max(fc.w, 1.0), 0.0, 0.45));
    }
    var o: VOut;
    o.imp = vec4f(0.0);
    o.imp_r = vec2f(abs(lp.x), -1.0);
    if (mat == MAT_LEAF && arch.bound.z < 3.0) { o.imp.z = 1.0 + max(rp.y, 0.0); } // (and how high over its foot)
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
    var world = inst.pos + rp + wind_offset(inst.pos + rp, v.color.a * (0.25 + 0.2 * scale), phase);
    // leaf_flutter: near the eye every leaf (or spray) also rocks on its stalk, a centimetre or two at the tip, each in
    // its own time (every vertex of a leaf has the leaf's own colour)
    if (mat == MAT_LEAF && v.color.a > 0.0 && !litter_v && d < 30.0) {
        let own = fract(dot(v.color.rgb, vec3f(12.9898, 78.233, 37.719)) * 43.7585);
        let amp = (0.004 + 0.016 * g_gust) * min(G.fog.w, 2.5) * (1.0 - smoothstep(18.0, 30.0, d));
        world += n * (v.uv.y * amp * sin(G.cam_pos.w * (4.0 + 5.0 * own) + own * 61.0));
    }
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
        // (the plants of the forest floor less so: the draw made the herbs a blue-green no leaf has)
        // (the trees of temperate woods by what they are: a birch is light and yellowish, an oak dark olive, a spruce darker)
        let ka = inst.packed & 0x3fu;
        var kind = rand_u(ka * 29u + 7u) - 0.5;
        if (ka < 10u) { var greens = KIND_GREEN; kind = greens[ka]; }
        kind *= select(1.0, 0.3, arch.bound.z < 3.0);
        let turn = smoothstep(0.90, 1.0, rand_u(sid * 11u + 3u)) * 0.5;
        let warm = (r2 - 0.5) * 0.34 + stand * 0.20 + block * 0.34 + kind * 0.46 + turn;
        tint = vec3f(0.64 + 0.62 * r1);
        tint *= vec3f(1.0 + 0.62 * warm, 1.0 + 0.16 * warm, 1.0 - 0.50 * warm) * (0.92 + 0.14 * stand) * (0.90 + 0.26 * block) * (1.0 + 0.40 * kind);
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
        // (sagebrush keeps its silver leaves through any drought, and bunch grass is straw already)
        if ((mat == MAT_LEAF && (inst.packed & 0x3fu) < 62u) || mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP || (mat == MAT_CAP && layer == 3u)) {
            let d = dryk * (0.64 + 0.36 * own);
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
    } else if (mat == MAT_LEAF && ((inst.packed & 0x3fu) == 26u || (inst.packed & 0x3fu) == 33u)) {
        // last year's leaves (litter.rs leaf; ARCH_LEAFLITTER, ARCH_DRIFT): tan to dark brown, each its own
        let ch = fract(dot(v.color.rgb, vec3f(12.9898, 78.233, 37.719)) * 43.7585);
        o.sea = vec4f(1.55 + 0.6 * ch, 0.80 + 0.8 * step(0.8, ch), 0.0, -1.0);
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
        // Pebbles are weathered greyer than the rock they broke from as well, and no two are alike.
        if (ai == 28u || in_river) {
            let grey = vec3f(dot(o.basis, vec3f(0.3, 0.6, 0.1)));
            let own = sid + u32(v.uv.x * 16.0 + 0.5) * 7919u;
            let q = rand_u(own * 31u + 5u);
            // (what a river carries comes from all over its hills: buff, pale quartz, rose, violet grey, slate)
            var hue = vec3f(1.52, 1.34, 1.02);
            if (q > 0.35) { hue = vec3f(1.85, 1.78, 1.62); }
            if (q > 0.55) { hue = vec3f(1.55, 1.12, 0.94); }
            if (q > 0.70) { hue = vec3f(1.12, 0.94, 0.98); }
            if (q > 0.85) { hue = vec3f(0.80, 0.86, 0.85); }
            o.basis = mix(mix(grey, o.basis, mix(0.45, 0.95, chip)), clamp(grey, vec3f(0.75), vec3f(1.15)) * hue, select(0.30 - 0.20 * chip, 0.90, in_river));
        }
        // (how far over the river's level this point is, in metres, plus ten: Instance::in_water)
        o.color.b = select(0.0, 10.0 + rp.y - (f32(bitcast<u32>(inst.pos.y) & 0xffu) * (1.8 / 255.0) - 0.6), in_river);
        if (in_river) { o.color.g *= 0.15; }
        // (a stone of one rock where two meet: its own rock's colour, not the blend; black basalt among pale limestone)
        if (stone_k < 4u) {
            var own = vec4f(0.0);
            own[stone_k] = 1.0;
            o.basis *= stone_rk(own) / max(stone_rk(rock_weights(AX.a.w, AX.b.w)), vec3f(0.05));
            // (weathered outside, a stone is greyer than its rock; red sandstone keeps more of its colour)
            o.basis = mix(vec3f(dot(o.basis, vec3f(0.3, 0.6, 0.1))), o.basis, select(0.40, 0.75, stone_k == 2u));
            // (and no two are alike: a vein of pale quartz here, a dark or a rusty one there)
            let q = hashf(i32(sid & 0xffffu), 7, 0x761u);
            let grey = vec3f(dot(o.basis, vec3f(0.3, 0.6, 0.1)));
            o.basis = mix(o.basis, grey * vec3f(1.62, 1.58, 1.50), 0.85 * smoothstep(0.70, 0.90, q));
            o.basis = mix(o.basis, grey * vec3f(0.62, 0.64, 0.68), 0.85 * (1.0 - smoothstep(0.12, 0.30, q)));
        }
    }
    // (frost blocks lie where snow does: less than no moss tells veg_material to lay a cap of it on them)
    if (mat == MAT_TRIPLANAR && (inst.packed & 0x3fu) == 61u) { o.color.g = -1.0; }
    // (a pebble is too low for the stained foot of a boulder: it was black all over)
    if (mat == MAT_TRIPLANAR && ai == 28u && !in_river) { o.color.b = -max(frost, 0.01); }
    if (mat == MAT_TRIPLANAR && ai == 29u) {
        // (olive, straw or brown like the moss of the floor round it, not one bright green)
        // (and every other one is left out: a few lie together, strewn evenly they were toys on a carpet)
        if (rand_u(sid * 83u + 9u) < 0.55) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        o.color.r *= 0.68 + 0.30 * rand_u(sid * 47u + 1u);
        o.basis *= mix(vec3f(1.05, 0.98, 1.10), vec3f(1.42, 1.04, 1.25), rand_u(sid * 71u + 2u));
    }
    if (frost > 0.0) {
        // (half of a handful lies under the snow, another half each time: six dark beads in one pattern looked dropped there)
        if (rand_u(sid * 67u + u32(v.uv.x * 16.0 + 0.5) * 101u) < 0.5 * frost * (1.0 - 0.8 * chip)) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        o.basis = mix(o.basis, vec3f(dot(o.basis, vec3f(0.3, 0.6, 0.1))) * vec3f(1.55, 1.50, 1.42), 0.6 * max(frost - chip, 0.0));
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
    // the tufts of tall grass and bunch grass (leaf 8, LEAF_GRASS in vegtex.rs): how far this one has cured to straw,
    // bunch grass (archetype 63) nearly all of it, tall grass as dry as the country is
    if (mat == MAT_LEAF && layer == 8u) {
        let dryk = smoothstep(0.05, 0.45, clamp(AX.a.x + AX.a.y * inst.pos.x + AX.a.z * inst.pos.z, 0.0, 1.0));
        o.basis = vec3f(select(0.85 * dryk, 0.95, (inst.packed & 0x3fu) == 63u) * (0.70 + 0.30 * r1), 3.0, 0.0);
    }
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
        // each fades out over the last stretch before it goes (and only there: with gone = 0 the lowest rg would be
        // faded to nothing close by as well, a stone that is not drawn but casts its shadow)
        if (gone > 0.0) { o.fade = min(o.fade, smoothstep(gone, gone + 0.10, rg)); }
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

// Crust lichen on a stone: round colonies on a grid of cells `size` metres wide, `much` of the cells (0..1) taken,
// their rims ragged with the grain of the stone (`grain`, its height map). Returns (cover, a number of the colony's own).
fn lichen(p: vec2f, size: f32, much: f32, seed: u32, grain: f32) -> vec2f {
    let q = rot2(p) * (0.5 / size);
    let c = floor(q);
    let r = hash2(i32(c.x), i32(c.y), seed);
    let u = vec4f(vec4u(r, r >> 8u, r >> 16u, r >> 24u) & vec4u(255u)) / 255.0;
    if (u.x > much) { return vec2f(0.0); }
    let d = length(q - c - 0.5 - 0.24 * (u.yz - 0.5)) + 0.30 * (grain - 0.5) + 0.12 * vnoise_d(q * 4.0, 94u).x;
    let rad = 0.18 + 0.24 * u.w;
    // (the middle of an old colony dies away first)
    return vec2f((1.0 - smoothstep(rad - 0.07, rad + 0.05, d)) * (1.0 - 0.45 * (1.0 - smoothstep(0.0, rad * 0.8, d))), fract(u.y * 7.0 + u.w * 3.0));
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
// How much sun a stem gets inside its own crown, by how little sky it sees: past the reach of fine shadows a trunk
// shone through the boughs from top to foot.
fn crown_gloom(ao: f32) -> f32 { return mix(0.12, 1.0, smoothstep(0.40, 0.85, ao)); }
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
        var moss = i.color.g * clamp(low * north + top * 0.9, 0.0, 1.0) * select(1.0, 0.72, layer == 1); // (a birch sheds its skin, and most of its moss with it)
        moss = smoothstep(0.58, 0.80, moss * 0.62 + patch_n * 0.28 + patch2 * 0.22 + (0.5 - a.a) * 0.3);
        // green algae film reaches higher than the moss cushions
        let algae = i.color.g * (0.25 + 0.75 * north) * (1.0 - smoothstep(0.3, 6.0, i.opos.y + (patch_n - 0.5) * 3.0)) * (0.35 + 0.65 * patch2);
        m.albedo = mix(m.albedo, mix(m.albedo * vec3f(0.60, 0.95, 0.40), vec3f(0.070, 0.105, 0.040), 0.45), smoothstep(0.30, 0.90, algae) * select(0.24, select(0.10, 0.03, layer == 1), layer == 1 || layer == 4 || layer == 5));
        // crustose lichen: sharp-edged pale grey-green crusts, flat and matt, more of them on the shaded side
        // (noise taken on the two upright planes and blended by facing, so the blotches are round on every side)
        let cz = smoothstep(0.3, 0.7, wn.z * wn.z / max(wn.x * wn.x + wn.z * wn.z, 1e-4));
        let sd = f32(i.seed % 17u);
        let crust_n = mix(fbm(i.opos.zy * 15.0 + sd, 2u, 85u), fbm(i.opos.xy * 15.0 + sd, 2u, 87u), cz) * 0.5 + 0.5;
        // small, soft-edged, mostly on the weather side (-X); smooth barks only: on furrowed bark they read as paint
        let weather = smoothstep(-0.3, 0.8, -wn.x);
        let crust = smoothstep(0.70, 0.80, crust_n * 0.72 + patch_n * 0.16 + (a.a - 0.5) * 0.14 + 0.10 * weather) * (1.0 - young) * select(0.0, 0.6, layer == 1);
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
        let lg = select(leaf_mip(layer, duv1, duv2), LITTER_MIP, i.sea.w < -0.5);
        let a = textureSampleGrad(leaf_a, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg);
        let b = textureSampleGrad(leaf_b, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg);
        let plate = smoothstep(14.0, 45.0, dist);
        var leaf = a.rgb;
        // (the scans' leaf stalks are red: strewn over a whole crown they read as orange scratches)
        if (layer >= 13 && layer <= 16) { leaf = mix(leaf, leaf.g * vec3f(1.05, 1.0, 0.52), smoothstep(0.95, 1.20, leaf.r / max(leaf.g, 0.01))); }
        m.albedo = leaf * i.color;
        // One crown is many greens: a bough in full light is yellower, one grown in the shade bluer and darker, an
        // old spray olive (patches of a metre or two, which the baked far view averages out)
        let patchy = fbm(vec2f(i.opos.x * 0.55 + i.opos.y * 0.41 + f32(i.seed % 61u), i.opos.z * 0.55 - i.opos.y * 0.37), 2u, 83u) * (1.0 - smoothstep(60.0, 160.0, dist));
        m.albedo *= vec3f(1.0 + 0.24 * patchy, 1.0 + 0.10 * patchy, 1.0 - 0.18 * patchy);
        if (i.sea.x + i.sea.z > 0.0) { m.albedo = season_leaf(m.albedo, i.sea, (i.ao - 0.5) * 0.5); }
        if (i.basis.y > 2.5) {
            // cured grass: pale straw, whatever its green was
            let sl = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
            m.albedo = mix(m.albedo, sl * vec3f(1.24, 1.13, 0.82), i.basis.x);
        } else if (i.basis.y > 1.5) {
            // sagebrush: silvery grey-green, hardly any of the leaf green left
            let sl = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
            m.albedo = mix(m.albedo, vec3f(sl), 0.70) * vec3f(1.62, 1.70, 1.52);
        }
        // the inside of a crown is dark: leaves there see little sky and less sun
        // (deeper still for a broadleaf one stands before: between its lit boughs one looks into its shade)
        m.albedo *= mix(select(0.55, 0.70, layer < 4) * select(1.0, mix(0.62, 1.0, smoothstep(25.0, 70.0, dist)), layer < 4 || (layer >= 13 && layer <= 16)), 1.0, smoothstep(0.20, 0.80, i.ao));
        // Cut-out threshold relaxes with distance so thin leaves keep their coverage in the mips.
        // (needle sprays keep a firmer threshold or they fatten into solid blobs)
        let needle = is_needle(layer);
        // the mips keep the coverage of the full image (vegtex.rs), so the cut stays near one half
        let thr = mix(0.5, select(0.42, 0.46, needle), smoothstep(12.0, 90.0, dist));
        m.alpha = a.a - thr;
        // (at arm's length a leaf is a relief of veins with a net of finer ones between them, and its cut edge is pale)
        let hand = select(0.0, 1.0 - smoothstep(0.9, 2.6, dist), single_leaf(layer));
        if (hand > 0.0) {
            let net = min(abs(vnoise_d(i.uv * 46.0, 261u).x), abs(vnoise_d(i.uv * 61.0 + 9.1, 262u).x));
            m.albedo *= 1.0 + hand * (0.20 * (1.0 - smoothstep(0.02, 0.13, net)) - 0.07 + 0.35 * (1.0 - smoothstep(0.50, 0.62, a.a)));
        }
        let tn = unpack_normal(b, 1.0 + 1.1 * hand);
        let card_n = perturb(ng, dp1, dp2, duv1, duv2, vec3f(tn.xy * select(-1.0, 1.0, front), tn.z));
        // Blend the true leaf normal with the smooth crown normal: detail up close, calm shading far away.
        var crown = m.normal;
        if (dot(crown, view) < -0.25) { crown = normalize(crown + view * 0.6); }
        let near = 1.0 - smoothstep(2.5, 9.0, dist);
        m.normal = normalize(mix(card_n, crown, mix(0.36, 0.80, smoothstep(10.0, 90.0, dist)) * (1.0 - 0.3 * near)));
        m.translucency = b.z * select(1.0, 0.25, needle);
        if (i.basis.y > 2.5) { m.translucency *= 1.0 - 0.7 * i.basis.x; } // (straw is a dry tube: little light comes through it)
        if (needle) { m.albedo *= vec3f(0.90, 1.05, 0.86); }
        // (a spruce shoot seen from below shows the pale, bluish side of its needles)
        if (layer == 18 && ng.y < 0.0) { m.albedo = mix(m.albedo, dot(m.albedo, vec3f(0.3, 0.6, 0.1)) * vec3f(1.10, 1.38, 1.22), min(-ng.y * 0.8, 0.6)); }
        // A few metres off the normal map's leaves have run together and the whole spray would be lit as one plate.
        // Its leaves still hang every way: each leaf-sized piece keeps a lean and a tone of its own.
        let apart = smoothstep(3.0, 9.0, dist) * (1.0 - 0.6 * plate);
        if (apart > 0.0) {
            let cell = floor(i.uv * select(13.0, 9.0, needle) + vec2f(0.35 * sin(i.uv.y * 31.0), 0.35 * sin(i.uv.x * 27.0)));
            let own = u32(i32(cell.x + 64.0) * 131 + i32(cell.y + 64.0) * 977) + i.seed * 7u;
            let lean = vec3f(rand_u(own), rand_u(own + 7919u), rand_u(own + 15839u)) - 0.5;
            let broad = layer < 4;
            m.normal = normalize(m.normal + lean * select(1.5, 1.9, broad) * apart);
            // (in a spray some leaves lie on top and some in the shade of those: also under a grey sky, which lights all alike)
            m.albedo *= 1.0 + (rand_u(own + 23761u) - 0.5) * select(0.36, 0.72, broad) * apart;
            // (a tuft stands before the next one's shade)
            if (layer < 4) { m.albedo *= 1.0 + 0.32 * leaf_tuft(i) * apart; }
            // (and one in the next one's shade lets no sun through)
            m.translucency *= mix(1.0, 0.25 + 1.15 * rand_u(own + 31337u), apart);
        }
        // the blade thins towards its margin: a bright rim when the sun is behind it
        m.translucency = min(m.translucency + (1.0 - smoothstep(0.5, 0.85, a.a)) * 0.45 * near, 1.0);
        m.foliage = 1.0;
        // waxy upper cuticle: a sheen that comes and goes with the angle, broken up by the veins
        m.roughness = mix(0.62, 0.58 + 0.06 * b.z, near * select(1.0, 0.3, needle));
        if (i.sea.w < -0.5) {
            // a shed leaf lies dry and matte on the ground: no waxy sheen (it showed the sky, a grey cast at a
            // grazing look), no sun through it, and it sits in the litter's own shade
            // most of them are last week's or last year's: wet through and dark, gone in blotches; few are dry and pale
            let own = 0.5 + 0.5 * sin(i.sea.x * 41.0);
            let rot = smoothstep(-0.35, 0.45, vnoise_d(i.uv * 4.3 + i.sea.x * 97.0, 251u).x + 1.1 * (0.42 - own));
            m.roughness = mix(0.92, 0.76, rot * (1.0 - own));
            m.translucency *= 0.2;
            m.albedo *= mix(0.72, 0.30, 1.0 - smoothstep(0.35, 0.97, own)) * mix(vec3f(1.0, 0.97, 0.95), vec3f(0.50, 0.46, 0.46), rot);
        }
        // the face turned towards the ground is the leaf's underside, whichever way the card was wound
        if (ng.y < -0.05 && !needle) {
            // paler, matte underside
            let l = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
            // (a willow's is silvery with fine hair)
            let silver = layer == 26;
            m.albedo = mix(m.albedo, vec3f(l * 1.1, l * 1.2, l * 0.85) * select(vec3f(1.0), vec3f(1.45, 1.38, 1.62), silver), select(0.28, 0.72, silver) * (1.0 - plate)) * mix(0.85, 1.0, plate);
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
            let pk = imp_pick(i);
            a = mix(textureSampleGrad(imp_a, veg_samp, u0, layer, g1, g2), textureSampleGrad(imp_a, veg_samp, u1, layer, g1, g2), pk);
            b = mix(textureSampleGrad(imp_b, veg_samp, u0, layer, g1, g2), textureSampleGrad(imp_b, veg_samp, u1, layer, g1, g2), pk);
            let dz = mix(textureSampleGrad(imp_c, veg_samp, u0, layer, g1, g2).r, textureSampleGrad(imp_c, veg_samp, u1, layer, g1, g2).r, pk);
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
        if (mat == MAT_IMPOSTOR) {
            let lv = imp_leaves(i, duv1, duv2);
            let leafy = lv.z * smoothstep(0.05, 0.4, b.z);
            m.albedo *= 1.0 + (lv.y - 0.5) * 0.7 * leafy;
            m.normal = normalize(m.normal + (right * lv.x + up * (lv.y - 0.5)) * 0.9 * leafy);
        }
        let bo = imp_boughs(i, m.depth, m.normal, length(dpdx(i.rel)));
        // (a conifer's narrow spire has whorls, not domes: only a little of it)
        let bw = bo.w * smoothstep(0.05, 0.4, b.z) * mix(0.35, 1.0, smoothstep(2.4, 4.2, imp_half(i.imp_r.x)));
        m.normal = normalize(mix(m.normal, bo.xyz, 0.55 * bw));
        m.albedo *= 1.0 + bw * (g_bough - 1.0);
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
        m.albedo *= mix(0.72, 1.05, pit);
        // The mesh this card stands for shades itself: only the leaves on the sunward shell of the crown are
        // in the sun, the rest of the crown lies in its own shadow. A card cannot cast that shadow on itself,
        // so it is worked out from where the texel sits in the crown.
        var rad = right * (i.uv.x * 2.0 - 1.0) + up * (i.uv.y * 2.0 - 1.0) + vec3f(0.0, 0.7, 0.0);
        if (mat == MAT_IMPOSTOR) {
            rad = right * (i.uv.x * 2.0 - 1.0) + vec3f(0.0, 1.3, 0.0) * (i.uv.y * 2.0 - 1.15) + fwd * (dot(m.depth, fwd) / max(imp_half(i.imp_r.x), 0.01) + 0.25);
        }
        let own_shade = smoothstep(-0.50, 0.45, dot(normalize(rad), G.sun_dir.xyz));
        m.albedo *= mix(0.68, 1.0, own_shade);
        m.alpha *= smoothstep(0.16, 0.66, a.a);
        m.alpha -= 0.5;
        m.translucency = b.z;
        m.foliage = smoothstep(0.05, 0.4, b.z);
        m.ao = b.w * mix(0.55, 1.0, pit);
        // (the stem inside a crown stands in the shade of the boughs round it, which the card cannot cast)
        m.sun = mix(crown_gloom(b.w), 1.0, m.foliage);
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
            let tf = 15.3 / 4.0;
            let wpp = (i.rel + (G.cam_pos.xyz - floor(G.cam_pos.xyz / tf) * tf)) / tf;
            let wq = vec3f(wpp.x, wpp.y + wpp.x * 0.17 - wpp.z * 0.11, wpp.z);
            let e1 = dp1 / tf; let e2 = dp2 / tf;
            let f1 = vec3f(e1.x, e1.y + e1.x * 0.17 - e1.z * 0.11, e1.z);
            let f2 = vec3f(e2.x, e2.y + e2.x * 0.17 - e2.z * 0.11, e2.z);
            on = m.normal;
            px = wq.zy; py = wq.xz; pz = wq.xy;
            gx1 = f1.zy; gx2 = f2.zy; gy1 = f1.xz; gy2 = f2.xz; gz1 = f1.xy; gz2 = f2.xy;
        }
        // (a pebble split by frost: each part of the round mesh takes the direction of the nearest of its own fourteen faces)
        if (layer == SURF_ROCK && i.color.b < -0.05) {
            // (its edges have chipped and worn: with borders as straight as the faces a large one was a model of few triangles)
            var nw = m.normal;
            if (dist < 14.0) {
                let e1 = vec3f(vnoise_d(i.opos.xz * 42.0, 91u).x, vnoise_d(i.opos.xy * 42.0, 92u).x, vnoise_d(i.opos.zy * 42.0, 93u).x);
                let e2 = vec3f(vnoise_d(i.opos.xz * 130.0, 94u).x, vnoise_d(i.opos.xy * 130.0, 95u).x, vnoise_d(i.opos.zy * 130.0, 96u).x);
                nw = normalize(nw + (0.30 * e1 + 0.20 * e2) * (1.0 - smoothstep(6.0, 14.0, dist)));
            }
            let face = split_face(i.seed * 61u + u32(i.uv.x * 16.0 + 0.5) * 7919u, nw).xyz;
            m.normal = normalize(mix(nw, face, -0.74 * i.color.b));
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
        let a = textureSampleGrad(surf_a, veg_samp, px, layer, gx1, gx2) * w.x + textureSampleGrad(surf_a, veg_samp, py, layer, gy1, gy2) * w.y + textureSampleGrad(surf_a, veg_samp, pz, layer, gz1, gz2) * w.z;
        let bx = textureSampleGrad(surf_b, veg_samp, px, layer, gx1, gx2);
        let by = textureSampleGrad(surf_b, veg_samp, py, layer, gy1, gy2);
        let bz = textureSampleGrad(surf_b, veg_samp, pz, layer, gz1, gz2);
        let b = bx * w.x + by * w.y + bz * w.z;
        // (ground agent) rock tone: per-vertex tone, a broad object-space drift so the 2.4 m tile
        // never reads as a pattern, darker rain-streaked sides and paler bleached tops
        let drift = fbm(i.opos.xz * 0.8 + i.opos.yy * 0.6 + vec2f(f32(i.seed % 13u)), 3u, 77u);
        let streak = fbm(vec2f(i.opos.x * 2.6 + i.opos.z * 1.9, i.opos.y * 0.35), 3u, 76u) * (1.0 - abs(on.y));
        m.albedo = a.rgb * select(i.basis, vec3f(1.0), bedrock || layer == SURF_LITTER) * i.color.r * select(0.72, 0.76, bedrock) * (1.0 + 0.22 * drift) * (1.0 - 0.28 * smoothstep(0.0, 0.5, streak)) * mix(0.9, select(1.02, 1.1, bedrock), smoothstep(0.2, 0.9, on.y)); // (ground agent) loose stone: weathered grey, not chalk
        // Loose stones: crusts of lichen, pale grey-green and a little ochre, thickest on the tops (only where moss
        // could grow too, i.color.g), and a stained foot where rain throws the soil up.
        if (layer == SURF_ROCK) {
            // Read by the face it grows on (from above it ran down the sides in streaks), as round colonies a few
            // centimetres across that crowd together on the old faces: single wide patches looked like camouflage.
            let alive = smoothstep(-0.25, 0.6, on.y) * smoothstep(0.02, 0.3, i.color.g) * (1.0 - smoothstep(30.0, 70.0, dist));
            if (alive > 0.0) {
                let wa = abs(on);
                var q = i.opos.xy;
                if (wa.y >= wa.x && wa.y >= wa.z) { q = i.opos.xz; } else if (wa.x >= wa.z) { q = i.opos.zy; }
                let much = clamp(0.42 + 0.9 * fbm(q * 1.7 + f32(i.seed % 29u), 2u, 92u), 0.0, 0.85) * alive;
                let big = lichen(q, 0.085, much, i.seed, a.a);
                let small = lichen(q.yx + 3.7, 0.034, much * (1.0 - smoothstep(8.0, 20.0, dist)), i.seed + 7u, a.a);
                let lum = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
                // (its colour goes with the light and dark of the stone under it: a thin crust, not paint)
                let hue_b = select(vec3f(0.96, 1.02, 0.86), vec3f(1.25, 0.93, 0.42), big.y > 0.90);
                let hue_s = select(vec3f(1.02, 1.04, 0.93), vec3f(0.45, 0.46, 0.42), small.y > 0.55);
                m.albedo = mix(m.albedo, hue_s * mix(lum, 0.24, 0.4), 0.45 * small.x);
                m.albedo = mix(m.albedo, hue_b * mix(lum, 0.27, 0.5) * (0.8 + 0.4 * a.a), 0.5 * big.x);
            }
            let foot = (1.0 - smoothstep(0.04, 0.32, i.opos.y + 0.12 * drift)) * select(1.0, 0.0, i.color.b != 0.0);
            m.albedo *= mix(vec3f(1.0), vec3f(0.62, 0.55, 0.47), 0.7 * foot);
        }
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
        // (ground agent) heaps of drifted leaves wear the forest floor's own litter texture
        if (layer == SURF_LITTER) { m.albedo = a.rgb * i.color.r; }
        m.roughness = b.z;
        var drowned = 0.0;
        // (a stone in a river is dark and shiny as far up as the water laps at it, and green with slime under it)
        if (layer == SURF_ROCK && i.color.b > 0.0) {
            let above = i.color.b - 10.0;
            let wet = 1.0 - smoothstep(0.070, 0.095, above + 0.05 * drift + 0.02 * (a.a - 0.5));
            let slime = 1.0 - smoothstep(-0.03, 0.01, above);
            m.albedo = mix(m.albedo, (0.35 * m.albedo + 0.65 * dot(m.albedo, vec3f(0.3, 0.6, 0.1))) * vec3f(0.98, 0.96, 0.78), 0.7 * slime);
            m.albedo *= mix(vec3f(1.0), vec3f(0.13, 0.125, 0.11), wet);
            m.roughness = mix(m.roughness, 0.66, wet);
            // (the deeper it lies the more it wears the silt of the bed, and nothing under water shines)
            drowned = smoothstep(0.0, 0.05, -above);
            m.albedo = mix(m.albedo, vec3f(0.070, 0.063, 0.046) * (0.7 + 0.6 * a.a), drowned * mix(0.45, 0.85, smoothstep(0.02, 0.25, -above)));
            m.roughness = mix(m.roughness, 0.95, drowned);
        }
        // whiteout-style detail: add the tangent-plane bumps of the dominant projections
        let nx = perturb(m.normal, dp1, dp2, gx1, gx2, unpack_normal(bx, 1.0));
        let ny = perturb(m.normal, dp1, dp2, gy1, gy2, unpack_normal(by, 1.0));
        let nz = perturb(m.normal, dp1, dp2, gz1, gz2, unpack_normal(bz, 1.0));
        let geo = m.normal;
        m.normal = normalize(mix(nx * w.x + ny * w.y + nz * w.z, geo, 0.7 * drowned));
        // moss cushions on the upward faces, thicker on the north side
        let patch_n = fbm(i.opos.xz * 1.9 + vec2f(f32(i.seed % 17u)), 3u, 78u) * 0.5 + 0.5;
        var moss = i.color.g * smoothstep(0.35, 0.8, geo.y + 0.25 * geo.z) ;
        if (layer == SURF_LITTER) { moss = 0.0; } // (ground agent)
        // Snow on a stone that stands in it: a cap on the top, thin and torn at its edge, and a bank blown against the foot.
        if (layer == SURF_ROCK && i.color.g < -0.5) {
            let rag = 0.5 * (patch_n - 0.5) + 0.35 * (0.5 - a.a);
            let cap = max(smoothstep(0.62, 0.78, geo.y + rag), 1.0 - smoothstep(0.10, 0.20, i.opos.y - 0.5 * rag));
            // (close by the wind has left dents and lips in it: without them the cap was a sheet of paper)
            var sn = geo;
            var dent = 0.0;
            let lies = cap * smoothstep(0.30, 0.75, geo.y) * (1.0 - smoothstep(12.0, 30.0, dist));
            if (lies > 0.01) {
                let sq = i.opos.xz * vec2f(3.2, 5.5) + vec2f(i.opos.y * 1.3, f32(i.seed % 23u));
                let s0 = fbm(sq, 4u, 0x7c1u);
                let sd = vec2f(fbm(sq + vec2f(0.12, 0.0), 4u, 0x7c1u) - s0, fbm(sq + vec2f(0.0, 0.12), 4u, 0x7c1u) - s0) * (1.0 / 0.12);
                sn = normalize(geo - vec3f(sd.x, 0.0, sd.y) * (0.11 * lies));
                dent = lies * (1.0 - smoothstep(-0.6, 0.1, s0));
            }
            m.albedo = mix(m.albedo, vec3f(0.80, 0.82, 0.865) * mix(vec3f(1.0), vec3f(0.86, 0.90, 0.95), dent), cap);
            m.roughness = mix(m.roughness, 0.6, cap);
            m.normal = normalize(mix(m.normal, sn, 0.85 * cap));
        }
        moss = smoothstep(0.62, 0.86, moss * 0.42 + patch_n * 0.62 + (0.5 - a.a) * 0.5); // (ground agent) patchy, in the hollows of the grain
        if (moss > 0.01) {
            let ma = textureSampleGrad(surf_a, veg_samp, py * 2.0, SURF_MOSS, gy1 * 2.0, gy2 * 2.0);
            let mb = textureSampleGrad(surf_b, veg_samp, py * 2.0, SURF_MOSS, gy1 * 2.0, gy2 * 2.0);
            m.albedo = mix(m.albedo, mix(vec3f(dot(ma.rgb, vec3f(0.3, 0.6, 0.1))), ma.rgb, 0.7) * 0.6, moss);
            m.normal = normalize(mix(m.normal, perturb(geo, dp1, dp2, gy1 * 2.0, gy2 * 2.0, unpack_normal(mb, 1.0)), moss));
            m.roughness = mix(m.roughness, 0.95, moss);
        }
        if (!bedrock && layer != SURF_LITTER) { m.albedo *= mix(0.6, 1.0, smoothstep(0.0, select(0.3, select(0.04, 0.012, i.color.b < -0.05), layer == SURF_ROCK && i.color.b < 0.0), i.opos.y)); } // (ground agent) outcrops are buried: no dark foot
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
        alb = mix(vec3f(lum_f) * vec3f(1.04, 1.03, 0.86), alb, mix(0.80, 0.70, smoothstep(25.0, 260.0, length(i.rel))));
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
    // (light goes from leaf to leaf until it finds a way out: the shade in a crown is green, never black)
    s.ao = mix(select(0.35, 0.75, foliage), 1.0, m.ao);
    s.sun_occ = m.sun;
    if ((i.mat & 0xffu) == MAT_BARK) { s.sun_occ *= mix(1.0, crown_gloom(i.ao), smoothstep(25.0, 70.0, length(i.rel))); }
    // (snow on leaves and needles by the one rule for every distance: tree_snow in lighting.wgsl)
    s.foliage = m.foliage;
    if (foliage) {
        // A crown seen from afar is a rough volume: leaves shadow each other's highlights, so the
        // gloss of single leaves must fade with distance or far crowns turn white under the sky.
        let far = smoothstep(6.0, 70.0, length(i.rel));
        s.rough = mix(m.roughness, 0.97, far);
        // (a leaf of the forest floor is dusty and lies flat: with a tree leaf's wax it mirrors the sky all over)
        s.f0 = mix(select(0.028, 0.012, m.roughness > 0.8 || ((i.mat >> 8u) & 0xffu) == 11u), 0.004, sqrt(far));
        // (close by every leaf is a thin sheet of its own: lit on the side that faces the sun, glowing on the other,
        // dark in another's shadow. From some steps back a crown is a cloud of leaves: light goes on from one to the next, so
        // its shaded side is dim and green, not black)
        let blend = smoothstep(3.0, 20.0, length(i.rel));
        s.wrap = mix(0.12, 0.35, blend) * (1.0 - m.canopy);
        // (broad leaves hand the light on far more than needles do: at noon the shaded half of a maple is a full mid green)
        let broad = f32(((i.mat >> 8u) & 0xffu) < 4u && (i.mat & 0xffu) == MAT_LEAF);
        s.leak = mix(0.10, mix(0.34, 0.44, broad), blend) * (1.0 - m.canopy);
        var among = 1.0; // (what the grass round a low plant lets through of a low sun)
        // (a crown catches the sun over the shade it stands in and hands it down; a tuft of grass in the shade of a hill does not:
        // it glowed gold in a meadow the sun had left)
        // (herbs, bushes and saplings neither, once the sun is low: imp.z marks them, see vs)
        if (i.basis.y > 2.5) { s.leak = 0.0; }
        if ((i.mat & 0xffu) == MAT_LEAF && i.imp.z > 0.5) {
            s.leak *= smoothstep(0.15, 0.45, G.sun_dir.y);
            // (and in the open it stands among grass as high as itself: a low sun reaches its top, not its foot)
            if (G.sun_dir.y < 0.6 && i.imp.z < 1.4) {
                let open = smoothstep(0.5, 0.9, sky_visibility(i.rel, s.up, i.clip.xy, 1.0));
                among = mix(1.0, sward_sun(0.5 * (1.4 - i.imp.z)), open);
                s.sun_occ *= among;
            }
        }
        // (a turned leaf has lost its chlorophyll: the light that comes through it is warm, not green)
        // (light that has gone through a leaf has met its green twice as long as light thrown back: yellow-green and
        // strong, brighter than the lit side of the same leaf; hardly any comes through a needle)
        let glow = 1.7 * alb * mix(vec3f(1.00, 1.08, 0.38), vec3f(1.30, 0.90, 0.38), clamp(i.sea.x, 0.0, 1.0)) * mix(0.25, 1.0, smoothstep(0.30, 0.85, height01));
        // (against a low sun the rim of a crown glows; through the middle hang ten leaves one behind the other, and that
        // is dim. A needle lets next to nothing through.)
        // (beyond the reach of the shadow map nothing says which side of a crown the rest of it shades: what glows is its rim,
        // a third of it, or a far slope against the sun is strewn with bright blots)
        let unshaded = smoothstep(0.4 * G.cascade_splits.w, G.cascade_splits.w, length(i.rel));
        let thin = mix(mix(0.22, 0.42, broad), 1.0, smoothstep(0.45, 0.95, height01)) * mix(1.0, 0.33, unshaded);
        let even = alb * mix(vec3f(0.85, 1.05, 0.45), vec3f(1.12, 0.84, 0.40), clamp(i.sea.x, 0.0, 1.0)) * (0.12 + 0.88 * m.translucency) * 1.7 * thin;
        s.trans = mix(glow * m.translucency, even, blend) * (1.0 - m.canopy);
        // (nor does the glow of the sky round that sun: it lit brown blades from behind like embers)
        s.trans *= mix(0.25, 1.0, among);
        // (a tuft of cured grass is a bundle: the straws behind shade those before them, or it glows like a lamp in a dark meadow)
        if (i.basis.y > 2.5) { s.trans *= mix(1.0, 0.42, i.basis.x); }
        // leaves deep in the crown or near the ground see little open sky
        s.sky_vis = mix(mix(mix(0.42, mix(0.60, 0.76, broad), blend), 1.0, height01 * height01), 1.0, m.canopy);
    } else {
        // bark is dark and deeply rough: at the usual 4 % the sky's mirror image outweighs its own colour and
        // shaded trunks turn blue
        s.f0 = select(0.03, 0.008, (i.mat & 0xffu) == MAT_BARK);
        // trunks stand under the canopy, in light that has come through leaves: not the blue of the open sky
        if ((i.mat & 0xffu) == MAT_BARK) { s.albedo *= mix(vec3f(1.06, 1.0, 0.90), vec3f(1.03, 1.0, 0.95), height01); }
        s.sky_vis = select(1.0, mix(0.22, 1.0, height01 * height01), (i.mat & 0xffu) == MAT_BARK);
        // the crown over a trunk is not the only one: neighbours close the sky as well, which the map of the
        // canopy knows (lit() reads it for ground that faces up only; a trunk or a boulder stands on that ground)
        let mb = i.mat & 0xffu;
        if (mb == MAT_BARK || mb == MAT_TRIPLANAR) {
            s.sky_vis = min(s.sky_vis, mix(0.12, 1.0, sky_visibility(i.rel + m.normal * 0.8, s.up, i.clip.xy, s.sky_vis)));
        }
        // (a bough right before the eye: what light finds its way between the twigs still shows its bark, never a black pipe. After the
        // canopy's own shade, which took it all away again)
        let at_hand = 1.0 - smoothstep(2.0, 6.0, length(i.rel));
        if ((i.mat & 0xffu) == MAT_BARK && at_hand > 0.0) {
            s.sky_vis = max(s.sky_vis, 0.50 * at_hand);
            s.ao = max(s.ao, 0.62 * at_hand);
        }
        // (ground agent) litter, cones and mushrooms lie on the floor under whatever stands above them
        // (not the solids of the low-poly art style, layers 2 and 3: those are whole trees and stones)
        if ((i.mat & 0xffu) == MAT_CAP && ((i.mat >> 8u) & 0xffu) < 2u) { s.sky_vis = 0.4; }
        // an animal's coat: plain diffuse falling to nothing at the edge of the sunlit side, where its own shadow
        // begins (light wrapped past that edge is cut off by the shadow map in a hard line, and a round neck reads
        // as two flat planes); instead the hair takes in more of the sky and of the light bounced off the ground,
        // so a dark animal's shadowed side is a deep, rounded brown, not a black cut-out
        if ((i.mat & 0xffu) == MAT_FAUNA || (i.mat & 0xffu) == MAT_BEAST) {
            s.ao = s.ao * 1.45;
            // a falling leaf lets the sun through; a mote scatters it forward and is barely there in the shade
            if (i.imp.w > 45.0) { s.trans = alb * 5.0; s.ao = 0.15; } else if (i.imp.w > 35.0) { s.trans = alb * 0.7; }
            else if (i.imp.w > 25.0 && (i.mat & 0xffu) == MAT_FAUNA) { s.albedo = butterfly_wing(i, alb); s.trans = s.albedo * 0.45; }
        }
    }
    // Impostors are lit where the crown surface really is, not on the flat card: the shadow lookup then
    // puts the sunward half of the crown in light and the far half in its own shade.
    g_place_snow = i.imp_r.y;
    var col = lit(s, i.rel + m.depth, i.clip.xy);
    // (the underside of a bough at arm's length: the needles round it are full of light and hand it on from every side,
    // which neither the sky over it nor the ground under it accounts for: it was a black pipe among lit shoots)
    if ((i.mat & 0xffu) == MAT_BARK && length(i.rel) < 6.0) {
        let near = 1.0 - smoothstep(2.0, 6.0, length(i.rel));
        col += s.albedo * sky_ambient(vec3f(0.0, 1.0, 0.0)) * vec3f(0.96, 1.0, 0.80) * sky_day(s.up) * (near * 0.55 * s.sky_vis * s.ao * (0.6 - 0.4 * s.n.y));
    }
    return apply_fog(col, i.rel);
}

// A baked tree seen from nearer than its texels are fine: x -0.5..0.5 and y 0..1 for each leaf-sized cell of the card,
// z how much of them shows (nothing where a texel is no wider than a pixel: the bake has all there is to see).
fn imp_leaves(i: VOut, duv1: vec2f, duv2: vec2f) -> vec3f {
    let px = max(length(duv1 * vec2f(256.0, 384.0)), length(duv2 * vec2f(256.0, 384.0))); // texels a pixel
    let on = 1.0 - smoothstep(0.35, 0.95, px);
    if (on <= 0.0) { return vec3f(0.0); }
    let q = i.uv * vec2f(256.0, 384.0) * 0.62;
    let c = floor(q + 0.42 * sin(q.yx * 2.3 + vec2f(0.0, 1.7)));
    let k = u32(i32(c.x) * 7919 + i32(c.y) * 104729) + i.seed * 13u + u32(i.imp.x) * 977u;
    return vec3f(rand_u(k) - 0.5, rand_u(k + 51787u), on);
}

// The boughs of a crown seen from afar. The baked pictures of a tree run together as they shrink and two of them are
// mixed, which left the smooth pad of a crown. A real one is a heap of boughs, each a dome of its own with a dark cleft
// round it: cells in the space of the crown (so the card seen from the side and the one from above agree), laid on the
// baked surface. xyz: the normal of the bough, w: how much of it is there, less as a bough shrinks to a pixel. The tone
// goes out in g_bough.
var<private> g_bough: f32 = 1.0;
// Which of the two baked views a leaf tuft of the card shows, 0 to 1. Blended evenly, two pictures of one tree taken 45
// degrees apart are a blur of both, without an edge anywhere; so each tuft shows one or the other and changes over by itself.
fn imp_pick(i: VOut) -> f32 {
    let half_w = imp_half(i.imp_r.x);
    let t = vnoise_d(i.uv * vec2f(2.0, 3.0) * half_w * 1.7 + f32(i.seed % 89u), 227u).x;
    return smoothstep(-0.07, 0.07, i.imp.z - 0.5 - t * 0.5);
}
// Sky between the outer sprays of a crown: how much of the card's leaves stay, by how deep inside the crown they are. The bake
// is a solid heap whose outline is smooth, since single leaves are finer than its texels.
fn imp_lace(i: VOut, u: vec2f, layer: i32) -> f32 {
    let half_w = imp_half(i.imp_r.x);
    let broad = smoothstep(2.4, 4.2, half_w);
    if (broad <= 0.0) { return 1.0; }
    let deep = textureSampleLevel(imp_a, veg_samp, u, layer, 4.0).a;
    if (deep > 0.93) { return 1.0; }
    let q = i.uv * vec2f(2.0, 3.0) * half_w;
    let o = f32(i.seed % 61u);
    let t = 0.62 * vnoise_d(q * vec2f(1.25, 1.6) + o, 229u).x + 0.50 * vnoise_d(q * vec2f(3.4, 4.1) - o, 233u).x;
    let leaf = smoothstep(0.05, 0.4, textureSampleLevel(imp_b, veg_samp, u, layer, 0.0).z);
    return mix(1.0, smoothstep(-0.10, 0.14, t + (deep - 0.50) * select(1.5, 2.6, deep < 0.5)), broad * leaf);
}
fn imp_boughs(i: VOut, depth: vec3f, n: vec3f, pix: f32) -> vec4f {
    g_bough = 1.0;
    let size = clamp(imp_half(i.imp_r.x) * 0.46, 0.7, 2.6);
    let on = 1.0 - smoothstep(0.22, 0.60, pix / size);
    if (on <= 0.0) { return vec4f(n, 0.0); }
    let w = i.rel + depth + G.cam_pos.xyz;
    // (the edge of a bough is made of tufts: without them it is a cobble)
    let fine = 1.0 - smoothstep(0.10, 0.34, pix);
    let tf = vnoise_d(vec2f(w.x + w.z * 0.73, w.y * 1.25 - w.z * 0.31) * 2.3, 239u) * fine;
    let p = (w + vec3f(tf.y, tf.x * 1.6, -tf.z) * 0.22) / size;
    let c = vec3i(floor(p));
    let f = p - floor(p);
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), f < vec3f(0.5)));
    var d1 = 9.0;
    var d2 = 9.0;
    var at = n;
    var id = 0u;
    for (var q = 0; q < 8; q++) {
        let off = base + vec3i(q & 1, (q >> 1) & 1, (q >> 2) & 1);
        let h = hash3(c + off, 71u);
        let v = f - vec3f(off) - (vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15);
        let d = dot(v, v);
        if (d < d1) { d2 = d1; d1 = d; at = v; id = h; } else if (d < d2) { d2 = d; }
    }
    let cleft = smoothstep(0.0, 0.34, sqrt(d2) - sqrt(d1));
    g_bough = mix(0.42, 1.16, cleft) * (1.0 + 0.30 * tf.x) * (1.0 - 0.45 * smoothstep(0.18, 0.55, -tf.x)) * (0.88 + 0.24 * f32(id >> 24u) / 255.0) * mix(0.86, 1.10, smoothstep(-0.4, 0.5, at.y));
    return vec4f(normalize(at + n * 0.35 + vec3f(tf.y, 0.4 * tf.x, tf.z) * 0.45), on);
}

// The tufts a crown's leaves hang in, a hand to an arm across, about -1 to 1: laid out in the tree, not on the card, so no two
// sprays are alike. Large tufts carry small ones, and every tree has its own size of both: one grain over a whole wood is
// the stamp of a machine.
fn leaf_tuft(i: VOut) -> f32 {
    let o = f32(i.seed % 61u);
    let k = 0.72 + 0.62 * f32((i.seed * 2654435761u) >> 24u) / 255.0;
    let q = i.opos * k;
    return 0.82 * vnoise_d(vec2f((q.x + q.z * 0.62) * 5.6 + o, q.y * 5.2 - q.z * 1.7), 211u).x + 0.68 * vnoise_d(vec2f((q.z - q.x * 0.58) * 13.5 - o, q.y * 12.6 + q.x * 3.1 + 17.3), 223u).x;
}
// How much of a broadleaf spray is there, some way off, 0 to 1: sky shows between its tufts and its rim is frayed. The card's
// own image has shrunk to an even oval by then, and a crown of even ovals is a stack of plates.
fn spray_lace(i: VOut) -> f32 {
    let rim = length(vec2f((i.uv.x - 0.5) * 2.0, (i.uv.y - 0.5) * 1.8));
    return smoothstep(-0.10, 0.12, leaf_tuft(i) + 0.50 - 0.60 * rim);
}

// The layers that hold one leaf each (vegtex.rs), not a spray of them.
fn single_leaf(layer: i32) -> bool { return layer >= 13 && layer <= 17; }
// The sprays of a broadleaf on one flat card (oak, birch, beech, maple, acacia, bamboo, willow): pushed aside as a whole too.
fn flat_spray(layer: i32) -> bool { return layer < 4 || layer == 23 || layer == 24 || layer == 26; }
// A single leaf that comes too near the eye for its size (some 12 degrees long) is pushed aside: 0 gone, 1 there. The whole
// leaf at once, each at its own moment: one that thinned out over half a metre hung there like a ghost of gauze. A leaf is flat
// on either side of its midrib, so from any pixel of it the screen derivatives lead to its middle and to its length.
fn leaf_aside(i: VOut, duv1: vec2f, duv2: vec2f, spray: bool) -> f32 {
    let dp1 = dpdx(i.rel);
    let dp2 = dpdy(i.rel);
    let det = duv1.x * duv2.y - duv1.y * duv2.x;
    if (abs(det) < 1e-16) { return 1.0; }
    let c = vec2f(0.5) - i.uv;
    let mid = i.rel + (dp1 * (c.x * duv2.y - c.y * duv2.x) + dp2 * (duv1.x * c.y - duv1.y * c.x)) / det;
    let long = length(dp2 * duv1.x - dp1 * duv2.x) / abs(det);
    let own = fract(dot(round(i.color * 255.0), vec3f(1.0, 17.0, 59.0)) * 0.6180340);
    let to = select(clamp(long * 4.8, 0.30, 1.10), clamp(long * 0.70, 0.30, 0.75), spray) * (0.85 + 0.30 * own);
    return smoothstep(to, to + 0.05, length(mid));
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
    if (mat == MAT_BEAST && i.uv.x > 0.0) {
        // a shell of fur: where a hair is as tall as this
        let s = bz_strand(i.opos, i.onormal, mix(430.0, 260.0, smoothstep(0.10, 0.45, i.uv.y)));
        a = 0.5 + (s.x - i.uv.x) * 4.0 - (1.0 - i.imp.w);
    } else if (mat == MAT_LEAF) {
        // (the single-leaf layers are drawn only near by, and their small mips have lost the leaf: a shed leaf
        // on the ground (sea.w -1, litter_v) a few metres off takes a finer one, or nothing of it is left)
        let lg = select(leaf_mip(layer, duv1, duv2), LITTER_MIP, i.sea.w < -0.5);
        let ta = textureSampleGrad(leaf_a, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg).a;
        a = ta - 0.5;
        // Close by the alpha is a distance field and cuts a clean outline. Once a pixel is wider than a few texels,
        // leaves and needles are finer than it: the small mips hold how much of it they cover (vegtex.rs COVER_MIP),
        // and that share of the pixels is drawn. A spray stays the lace of single leaves it is, at every distance.
        let texel = max(length(duv1), length(duv2)) * lg * 1024.0;
        let lod = log2(max(texel, 1e-3));
        // A spray seen edge-on is a flat card giving itself away as a streak: it goes, and those that face the eye stay.
        let edge = abs(dot(normalize(cross(dpdx(i.rel), dpdy(i.rel))), normalize(i.rel)));
        // (needles stand out of their card's plane; a broadleaf's sprays cross in pairs, treegen.rs emit_card_pair, so near by the
        // one of the two that is seen aslant can go early: its leaves are drawn out into smears)
        let aslant = select(vec2f(0.14, 0.40), mix(vec2f(0.32, 0.62), vec2f(0.14, 0.40), smoothstep(30.0, 70.0, length(i.rel))), layer < 4);
        let thin = select(aslant, vec2f(0.04, 0.16), is_needle(layer));
        let flat_on = mix(1.0, smoothstep(thin.x, thin.y, edge), smoothstep(4.0, 9.0, length(i.rel)));
        if (lod > 1.6) {
            var cover = flat_on * mix(smoothstep(0.26, 0.74, ta), min(ta * select(LEAF_FULL, NEEDLE_FULL, is_needle(layer)), 1.0), clamp(lod - 1.8, 0.0, 1.0));
            // (its own gaps between the leaves show the sky as long as a leaf is a pixel or two wide; past that the lace)
            if (layer < 4) { cover *= mix(1.0, spray_lace(i), smoothstep(3.6, 4.8, lod)); }
            a = select(-1.0, 1.0, cover > ign(i.clip.xy + vec2f(23.0, 41.0)));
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
        let w = texel * 0.1;
        if (lod <= 1.6 && flat_on < 0.99 && flat_on <= ign(i.clip.xy + vec2f(9.0, 37.0))) { a = -1.0; }
        if (lod <= 1.6 && a > -0.5 * w) {
            a = select(-1.0, 1.0, clamp(a / max(w, 1e-4) + 0.5, 0.0, 1.0) > ign(i.clip.xy + vec2f(71.0, 29.0)));
        }
        if (layer == 17 && lod <= 0.8 && a > 0.0 && i.sea.w > -0.5) {
            // insects have been at some of a shrub's leaves: a hole or two, each leaf its own (it has one colour throughout)
            let own = dot(round(i.color * 255.0), vec3f(1.0, 17.0, 59.0));
            let r = fract(own * vec4f(0.6180340, 0.7548777, 0.5698403, 0.3247180));
            if (r.x < 0.24) {
                let q = i.uv - vec2f(0.32 + 0.36 * r.y, 0.30 + 0.42 * r.z);
                let hole = min(length(q * vec2f(1.0, 0.8)) - 0.050 - 0.050 * r.w, length(q + vec2f(0.13 - 0.26 * r.w, 0.17)) - 0.045);
                // (the ragged edge only where it can matter)
                if (hole < 0.020 && (hole < -0.020 || hole + 0.020 * sin(atan2(q.y, q.x) * 5.0 + 20.0 * r.w) < 0.0)) { a = -1.0; }
            }
        }
        // a leaf right before the eye would fill half the view with one flat colour: one pushes it aside
        let near = dot(i.rel, i.rel);
        if (single_leaf(layer) || flat_spray(layer)) {
            if (near < 2.25 && leaf_aside(i, duv1, duv2, flat_spray(layer)) <= ign(i.clip.xy + vec2f(31.0, 7.0))) { a = -1.0; }
        } else if (near < 0.4225 && smoothstep(select(0.28, 0.14, layer == 18), select(0.65, 0.34, layer == 18), sqrt(near)) <= ign(i.clip.xy + vec2f(31.0, 7.0))) { a = -1.0; }
    } else if (mat == MAT_CAP && layer == 3) {
        // low-poly crowns: a lump the camera is about to enter thins out instead of filling the screen
        let r = length(i.rel);
        if (r < 3.0 && smoothstep(0.8, 3.0, r) <= ign(i.clip.xy + vec2f(31.0, 7.0))) { a = -1.0; }
    } else if (mat == MAT_IMPOSTOR) {
        let g1 = duv1 * vec2f(0.25, 0.375);
        let g2 = duv2 * vec2f(0.25, 0.375);
        let pk = imp_pick(i);
        let ta = mix(textureSampleGrad(imp_a, veg_samp, imp_uv(i.imp.x, i.uv), layer, g1, g2).a, textureSampleGrad(imp_a, veg_samp, imp_uv(i.imp.y, i.uv), layer, g1, g2).a, pk);
        let lv = imp_leaves(i, duv1, duv2);
        let ragged = ta + lv.x * lv.z * 1.1 * smoothstep(0.02, 0.25, ta) * (1.0 - smoothstep(0.80, 1.0, ta));
        a = (1.0 - smoothstep(0.82, 0.97, abs(i.imp.w))) * smoothstep(0.16 + 0.5 * imp_dry(i.imp_r.x), 0.66 + 0.5 * imp_dry(i.imp_r.x), ragged) - 0.5;
        if (a > 0.0) { a -= 1.0 - imp_lace(i, imp_uv(select(i.imp.x, i.imp.y, pk > 0.5), i.uv), layer); }
        if (i.sea.w > 0.0 && a > 0.0 && imp_patch(i) < i.sea.w) {
            // leaves down: what is left of this part of the crown is a thin haze of twigs (the wood stays)
            let bz = mix(textureSampleGrad(imp_b, veg_samp, imp_uv(i.imp.x, i.uv), layer, g1, g2).z, textureSampleGrad(imp_b, veg_samp, imp_uv(i.imp.y, i.uv), layer, g1, g2).z, pk);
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
    var noise = ign(i.clip.xy + vec2f(17.0, 43.0));
    // A crown changes over tuft by tuft: sprays that are half there hang about it like ghosts against the sky.
    if (mat == MAT_LEAF && (i.dither.x > 0.0 || i.dither.y < 1.0)) {
        let tuft = vec3i(floor(i.opos * 2.6 + 0.35 * sin(i.opos.zxy * 9.0)));
        noise = mix(noise, rand_u(u32(tuft.x * 73856093 ^ tuft.y * 19349663 ^ tuft.z * 83492791) + i.seed), 0.88);
    }
    if (noise < i.dither.x || noise >= i.dither.y) { return 0.0; }
    if (i.fade < 0.999 && i.fade <= ign(i.clip.xy)) { return 0.0; }
    return 1.0;
}

// The markings of a butterfly's wing, by the kind (imp.y: the same steps as the colours in fauna_pose), how deep inside the
// wing the point is (uv.x, 0 at the margin) and its place on the wing at rest (metres; the root is at the origin).
fn butterfly_wing(i: VOut, base: vec3f) -> vec3f {
    let k = i.imp.y;
    let q = vec2f(abs(i.opos.x), i.opos.z) / 0.68;
    let fore = smoothstep(-0.001, 0.002, q.y - q.x * 0.06);
    let ang = atan2(q.y - 0.002, q.x + 0.002);
    let r = length(q);
    let near = 1.0 - smoothstep(1.5, 6.0, length(i.rel));
    let rag = 0.05 * sin(ang * 23.0) + 0.03 * sin(ang * 41.0 + 1.0);
    let in_ = i.uv.x + rag * step(0.02, i.uv.x);
    let tip = fore * smoothstep(0.046, 0.053, q.x + 0.35 * q.y - 0.004 + rag * 0.05);
    let black = vec3f(0.016, 0.014, 0.013);
    // a row of spots along the margin, one between each two veins
    let cell = fract(ang * 3.8) - 0.5;
    let dots = 1.0 - smoothstep(0.14, 0.26, length(vec2f(cell, (i.uv.x - 0.17) * 2.6)));
    let eye = distance(q, vec2f(0.040, 0.018));
    let eye2 = distance(q, vec2f(0.032, -0.022));
    var c = base;
    var vein = 0.25;
    if (k < 0.30) {        // a white: dark tips, a spot in the middle of the fore wing
        c = mix(c, black * 2.2, 0.88 * tip);
        c = mix(c, black * 2.5, 0.85 * (1.0 - smoothstep(0.0030, 0.0042, distance(q, vec2f(0.035, 0.011)))));
    } else if (k < 0.52) { // a yellow: a dark margin, an orange spot on the hind wing
        c = mix(c, black * 2.0, 0.9 * (1.0 - smoothstep(0.16, 0.24, in_)));
        c = mix(c, vec3f(0.60, 0.16, 0.01), 0.8 * (1.0 - smoothstep(0.0025, 0.0045, distance(q, vec2f(0.026, -0.014)))));
    } else if (k < 0.72) { // an orange: black veins and margin with pale dots in it
        c = mix(c, black, max(1.0 - smoothstep(0.28, 0.36, in_), tip));
        c = mix(c, vec3f(0.62, 0.58, 0.48), 0.9 * dots);
        vein = 0.85;
    } else if (k < 0.86) { // a blue: a thin dark line inside a white fringe
        c = mix(c, black * 2.0, 0.85 * (1.0 - smoothstep(0.14, 0.20, in_)));
        c = mix(c, vec3f(0.62), 1.0 - smoothstep(0.04, 0.07, i.uv.x));
    } else {               // a brown: a tawny band with an eye on each wing
        c = mix(c, vec3f(0.27, 0.115, 0.03), 0.75 * smoothstep(0.18, 0.28, in_) * (1.0 - smoothstep(0.45, 0.60, in_)));
        let e = min(eye, eye2);
        c = mix(c, black, 1.0 - smoothstep(0.0038, 0.0046, e));
        c = mix(c, vec3f(0.7), 1.0 - smoothstep(0.0010, 0.0016, e));
    }
    // veins run out from the root; the scales round it are dusky
    let v = 1.0 - smoothstep(0.05, 0.11, abs(fract(ang * 3.8) - 0.0) * r * 30.0);
    let v2 = 1.0 - smoothstep(0.05, 0.11, (1.0 - fract(ang * 3.8)) * r * 30.0);
    c = mix(c, c * 0.25, vein * max(v, v2) * near * smoothstep(0.006, 0.014, r));
    return c * mix(0.45, 1.0, smoothstep(0.004, 0.018, r));
}

// Screen derivatives of what a fragment's material is looked up by.
struct VegGrad { p1: vec3f, p2: vec3f, uv1: vec2f, uv2: vec2f, o1: vec3f, o2: vec3f };
fn veg_grad(i: VOut) -> VegGrad { return VegGrad(dpdx(i.rel), dpdy(i.rel), dpdx(i.uv), dpdy(i.uv), dpdx(i.opos), dpdy(i.opos)); }

fn veg_shaded(i: VOut, front: bool, g: VegGrad) -> vec3f {
    var m = veg_material(i, front, g.p1, g.p2, g.uv1, g.uv2, g.o1, g.o2);
    let fauna = (i.mat & 0xffu) == MAT_FAUNA;
    if ((i.mat & 0xffu) == MAT_BEAST) { beast_material(i, &m); }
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
        let lod = log2(max(max(length(duv1), length(duv2)) * 1024.0, 1e-3));
        if (lod > 2.2) {
            // the small mips hold the share leaves cover (vegtex.rs COVER_MIP): that share of the light is held back,
            // in patches of a hand's width that stay put on the tree, and the ground is dappled
            let leafy = floor(vec2f(dot(i.opos, lx), dot(i.opos, ly)) / 0.07);
            a = min(ta * 1.3, 1.0) * select(1.0, spray_lace(i), layer < 4) - 0.04 - 0.92 * hashf(i32(leafy.x), i32(leafy.y), i.seed + 55u);
        }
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
