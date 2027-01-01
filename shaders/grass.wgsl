// RT_NO_REFLECTIONS: bark, rocks, animals and grass keep the sky in their reflection (lighting.wgsl RT_REFLECT)
// Procedural grass. Each instance is a tuft of blades on a camera-snapped grid; position, height and density come from
// world functions, worked out by `prep` as cells come into the grid. Each frame `gather` lists the tufts in view, each
// on the list of its level, and the draws take their counts from there.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;

const SPACING: f32 = 0.42;
const BLADES: u32 = 7u;
// Close to the eye the under-layer is blades too, UNDER more a tuft, short and thin, each with its own foot, and its cards
// are small tufts opening from one foot: a broad card's row of blades is a comb once one looks down at it.
const UNDER: u32 = 30u;
const UNDER_FROM: f32 = 6.0;
const UNDER_TO: f32 = 8.9;
// Under-layer: short cards, each cut into a row of fine blades in the fragment shader (thatch,
// dead straw, the mat that hides the ground between the tall blades). Near the camera only.
const CARDS: u32 = 9u;
const CARD_TEETH: f32 = 8.0;
// The far sward: beyond the blades, clumps on a lattice FAR times as wide, each a few upright cards cut into blades
const FAR: i32 = 4;
const FAR_TEETH: f32 = 8.5; // and up to four more
// Mown blades are drawn up to this distance (m)
const NEAR_BLADES: f32 = 15.0;
const SMOOTH_BLADES: f32 = 9.0; // up to this distance a blade bends in five steps, beyond it in one
// A town's lawns are mown: short blades, drawn this far, on ground where wild grass is cleared (mown_ground)
const MOWN_FAR: f32 = 26.0;
const MOWN_TEETH: f32 = 12.0;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) t: f32,
    @location(4) side: f32,
    @location(5) @interpolate(flat) card: u32,   // 0 = a tall blade, otherwise the card's seed
    @location(6) @interpolate(flat) form: f32,   // a card: how many blades are cut across it; -1 a seed head; 0 a blade
    @location(7) deep: f32,                      // metres of grass the sun comes through to here (sward_path in lighting.wgsl)
};
// How high a wild meadow stands at a tuft, most of its blades taken together.
fn sward_top(amount: f32, patch_n: f32, tall: f32, lush: f32) -> f32 {
    return 0.38 * (0.45 + 0.75 * amount) * (0.6 + 0.8 * patch_n) * tall * PL.bodies[0u].tint_a.w * (1.0 + 0.6 * lush) * smoothstep(0.1, 0.5, amount);
}

struct Tuft { a: vec4f, b: vec4f }; // a: x, h, z, amount (<0 = none); b: normal.x, the place's season (tuft_season), normal.z, its clump (clump_of)
// The ground normal of a tuft (its y comes back from x and z: the ground near the camera faces up).
fn tuft_normal(t: Tuft) -> vec3f { return vec3f(t.b.x, sqrt(max(1.0 - t.b.x * t.b.x - t.b.z * t.b.z, 0.0)), t.b.z); }
// The season of the tuft's own place (season_set at the prep pass, packed 9/5/5/5 bits): its grass dries, freshens
// and stands as tall as the trees round it have their season, not the camera's.
fn tuft_season(t: Tuft) -> vec4f {
    let u = u32(t.b.y);
    return vec4f(f32(u & 511u) / 127.75, f32((u >> 9u) & 31u) / 31.0, f32((u >> 14u) & 31u) / 31.0, 0.5 + f32((u >> 19u) & 31u) / 62.0);
}
// The crop a tuft is a plant of, -1 for grass: a mown tuft (bit 23 of its clump) with a height no lawn has; its number
// stands where the tint would (tuft_make).
fn tuft_crop(t: Tuft) -> i32 {
    if (!tuft_mown(t.b.w) || t.a.w < 0.0 || !biome_mode(0u)) { return -1; }
    let u = u32(t.a.w);
    return select(-1, i32((u >> 7u) & 31u), ((u >> 22u) & 3u) == 3u);
}
// How a field's plants are built: height and what it varies by, half-width of a blade, how far it leans, how far from the
// foot the blades start; how far late plants among the ripe stay green; the colour at the foot and at the tip. (0 ripe grain, 1 young grain, 2 vegetables, 5 rice,
// 7 stubble, as the crop layers of entity.wgsl)
const LEAF_FORM: f32 = 1000.0; // VOut.form of a broad leaf
struct Crop { h: f32, dh: f32, w: f32, lean: f32, spread: f32, late: f32, low: vec3f, top: vec3f };
// How far a place's grass is bunchgrass, by its tint: dry steppe and scrub stand in tussocks, a prairie is closed sod.
fn bunch_of(tint: vec3f) -> f32 { return smoothstep(1.12, 1.24, tint.r / max(tint.g, 0.01)); }
fn crop_look(c: i32) -> Crop {
    switch c {
        case 0: { return Crop(0.72, 0.48, 0.0017, 0.16, 0.23, 1.0, vec3f(0.105, 0.080, 0.040), vec3f(0.355, 0.262, 0.128)); }
        case 1: { return Crop(0.20, 0.13, 0.0036, 0.55, 0.10, 0.0, vec3f(0.050, 0.085, 0.024), vec3f(0.092, 0.150, 0.040)); }
        case 2: { return Crop(0.26, 0.13, 0.0560, 0.95, 0.03, 0.0, vec3f(0.050, 0.078, 0.027), vec3f(0.076, 0.112, 0.038)); }
        case 5: { return Crop(0.46, 0.20, 0.0042, 0.50, 0.05, 0.0, vec3f(0.050, 0.082, 0.022), vec3f(0.115, 0.165, 0.042)); }
        default: { return Crop(0.13, 0.07, 0.0021, 0.12, 0.23, 0.0, vec3f(0.230, 0.180, 0.095), vec3f(0.335, 0.270, 0.150)); }
    }
}
// What sets one plant of a planted row apart from its neighbours (x, y: about -0.7 to 0.7). Noise, not a hash: the tufts
// that make up one plant lie a hair apart and must all get the same answer.
fn plant_of(p: vec2f) -> vec2f { return vec2f(vnoise_d(p * 1.9, 69u).x, vnoise_d(p * 1.7 + 5.3, 70u).x); }
// How tall a crop stands at a place, about 1: richer and poorer soil a few strides across, and hollows where wind and rain
// have pressed it down (x: height, y: how far it is laid, 0 to 1). A field all of one height is a cut block.
fn crop_stand(crop: i32, p: vec2f) -> vec2f {
    let a = vnoise_d(p * 0.085, 63u).x;
    let b = vnoise_d(p * 0.31 + 7.7, 64u).x;
    let laid = select(0.0, smoothstep(0.36, 0.68, vnoise_d(p * vec2f(0.055, 0.085) + 31.0, 65u).x + 0.22 * b), crop == 0);
    if (crop == 2) {
        // (cabbage beside cabbage: one has made twice the leaf of the next, and here and there one never took)
        let one = plant_of(p);
        return vec2f((1.18 + 0.25 * a + 0.20 * b + 0.48 * one.x) * mix(0.30, 1.0, smoothstep(-0.66, -0.48, one.y)), 0.0);
    }
    return vec2f((1.0 + 0.50 * a + 0.42 * b) * (1.0 - 0.26 * laid), laid);
}
// How tall the plants stand for being near the field's edge, 0.40 to 1: poor and trodden, so the crop rises from its margin
// instead of standing there like a wall (tuft_make puts it in the free bits beside the crop's number).
fn crop_rim(t: Tuft) -> f32 { return 0.40 + 0.60 * f32((u32(t.a.w) >> 12u) & 31u) / 31.0; }
// The same bits in a cut field: how much loose straw lies there, 0 to 1.
fn straw_lies(t: Tuft) -> f32 { return f32((u32(t.a.w) >> 12u) & 31u) / 31.0; }
// Wild oats and late shoots stand over the ripe grain here and there.
fn oats(s: u32) -> bool { return rand_u(s + 61u) < 0.13; }
// Its colour at height t: no two plants alike, and broad drifts over the field: richer soil keeps the grain green longer,
// poor and dry places are bleached. `rim` (crop_rim): along the margin the plants stand thin, late and mixed with the grass
// that grows in from outside, so the field has no line where its colour begins.
fn crop_color(k: Crop, p: vec2f, s: u32, t: f32, rim: f32) -> vec3f {
    let drift = vnoise_d(p * 0.06, 61u).x;
    let small = vnoise_d(p * 0.23, 62u).x;
    let ripe = k.top.r > k.top.g;
    let planted = k.w > 0.02;
    var c = mix(k.low, k.top, smoothstep(0.05, 0.85, t)) * (0.68 + 0.54 * rand_u(s + 41u) + 0.50 * drift + 0.32 * small);
    // (straw that has been cut stays straw, and a leaf crop pales on poor soil instead of turning blue)
    c *= mix(vec3f(1.0), select(vec3f(0.72, 1.00, 0.68), vec3f(1.14, 1.04, 0.80), planted), smoothstep(-0.05, 0.6, -drift) * select(1.0, k.late, ripe)) * mix(vec3f(1.07, 0.98, 0.86), select(vec3f(0.90, 1.02, 1.04), vec3f(1.02, 0.96, 0.98), ripe && k.late == 0.0), rand_u(s + 43u));
    if (planted) {
        // each plant its own green: a deep one, a yellowish one, one that is starving
        let one = plant_of(p);
        c *= mix(vec3f(1.0), select(vec3f(0.74, 0.86, 0.84), vec3f(1.42, 1.16, 0.78), one.y > 0.0), smoothstep(0.05, 0.50, abs(one.y))) * (1.0 + 0.30 * one.x);
    }
    if (ripe) {
        let late = k.late * clamp(0.80 * (1.0 - smoothstep(0.42, 0.98, rim)) + 0.40 * smoothstep(0.25, 0.75, -small - 0.4 * drift), 0.0, 1.0);
        c = mix(c, mix(vec3f(0.060, 0.074, 0.026), vec3f(0.172, 0.166, 0.070), t) * (0.75 + 0.5 * rand_u(s + 44u)), step(rand_u(s + 47u), late) * 0.8 + 0.2 * late);
    }
    return c;
}

@group(2) @binding(0) var<storage, read> tufts: array<Tuft>;
@group(2) @binding(1) var<storage, read> far: array<Tuft>;   // the far sward's; [0] is FarHead
@group(2) @binding(2) var<storage, read> list: array<u32>;   // what is in view, a run of slots for each draw
@group(3) @binding(0) var<storage, read_write> tufts_w: array<Tuft>;

// The buffer wraps round: a lattice cell keeps its slot for as long as the grid covers it, so when the camera
// moves only the cells that enter the grid are worked out.
fn grass_side() -> i32 { return i32(min(u32(2.0 * G.misc.y / SPACING), 600u)); }
// The lowest cell of the grid, on the cube face.
fn grass_at() -> vec2i { return PL.grass_cell.xy + vec2i(i32(PL.grass.morph_start), i32(PL.grass.morph_end)); }
fn grass_low(n: i32) -> vec2i { return grass_at() - vec2i(n / 2); }
// The cell on the cube face that slot `ii` holds.
fn tuft_cell(ii: u32) -> vec2i {
    let n = grass_side();
    return slot_cell(ii, n, grass_low(n));
}
fn slot_cell(ii: u32, n: i32, low: vec2i) -> vec2i { return low + ((vec2i(i32(ii) % n, i32(ii) / n) - low) % n + n) % n; }
// The far lattice's cells are FAR near ones a side (>> 2 rounds down for negative cells too).
fn far_low(n: i32) -> vec2i { return (grass_at() >> vec2u(2u)) - vec2i(n / 2); }
// The head of the far buffer (renderer.rs): which cells are due (as PL.grass_cell.z), cells a side, how far it reaches
struct FarHead { due: i32, n: i32, reach: f32 };
fn far_head(t: Tuft) -> FarHead { return FarHead(bitcast<i32>(t.a.x), bitcast<i32>(t.a.y), t.a.z); }
// The far sward stands up where the blades thin out, and sinks into the ground at its end.
fn far_rise(dist: f32, reach: f32) -> f32 {
    return smoothstep(G.misc.y * 0.45, G.misc.y * 0.85, dist) * (1.0 - smoothstep(reach * 0.62, reach * 0.98, dist));
}

// Grass grows in clumps, blades of one plant and its runners: they share their height, their colour and the way they
// lean, away from the clump's middle. c: a place on the lattice, in cells. Returns the middle of its clump there and
// the clump's seed.
struct Clump { at: vec2f, seed: u32 };
fn clump_of(ci: vec2i, jitter: vec2f) -> Clump {
    let q = vec2i(floor(vec2f(ci) / 3.0));
    let c = vec2f(ci) + jitter;
    var best = Clump(c, 0u);
    var bd = 1e9;
    for (var i = 0; i < 9; i++) {
        let k = q + vec2i(i % 3 - 1, i / 3 - 1);
        let h = hash3(vec3i(k, PL.grass_cell.w), 0xc1a9u);
        let m = (vec2f(k) + vec2f(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0) * 3.0;
        let d = distance(m, c);
        if (d < bd) { bd = d; best = Clump(m, hash3(vec3i(k, PL.grass_cell.w), 0x3b17u)); }
    }
    return best;
}
struct ClumpBio { out: vec2f, d: f32, tall: f32, hue: f32, seed: u32, mown: bool, wood: bool }; // out: the way it splays, d: how far from its middle (0..1), wood: under trees
fn tuft_clump(w: f32) -> ClumpBio {
    let u = u32(max(w, 0.0));
    let a = f32((u >> 6u) & 127u) * (6.2831853 / 128.0);
    let s = (u >> 13u) & 511u;
    return ClumpBio(vec2f(cos(a), sin(a)), f32(u & 63u) / 63.0, rand_u(s * 7u + 1u), rand_u(s * 7u + 2u), s, tuft_mown(w), ((u >> 22u) & 1u) == 1u);
}
// (bit 23 of the clump: a mown lawn)
fn tuft_mown(w: f32) -> bool { return w >= 8388608.0; }
// How much of its grass a cell this far from the camera keeps, and whether its tuft is one of those kept.
fn tuft_keep(dist: f32) -> f32 { return 1.0 - smoothstep(G.misc.y * 0.35, G.misc.y, dist); }
fn tuft_kept(cell: vec2i, keep: f32) -> bool {
    return f32((hash3(vec3i(cell, PL.grass_cell.w), 0x6a55u) >> 7u) & 0xffu) / 255.0 <= keep;
}

// Per-frame prep: one thread per grid cell, does all the expensive world queries once. PL.grass_cell.z says which
// cells are due (renderer.rs grass_due): all of them (0), or those the camera's last step brought in and every eighth row.
// (binding 0: the near tufts for `prep`, the far ones for `prep_far`)
@compute @workgroup_size(64)
fn prep(@builtin(global_invocation_id) gid: vec3u) {
    let n_side = grass_side();
    let ii = gid.x + gid.y * 65535u * 64u;
    if (ii >= u32(n_side * n_side)) { return; }
    let low = grass_low(n_side);
    let ci = slot_cell(ii, n_side, low);
    if (cell_due(ii, ci, n_side, low, PL.grass_cell.z)) { tufts_w[ii] = tuft_make(ci, 1, G.misc.y + 4.0); }
}
@compute @workgroup_size(64)
fn prep_far(@builtin(global_invocation_id) gid: vec3u) {
    let hd = far_head(tufts_w[0]);
    let ii = gid.x;
    if (ii >= u32(hd.n * hd.n)) { return; }
    let low = far_low(hd.n);
    let ci = slot_cell(ii, hd.n, low);
    if (cell_due(ii, ci, hd.n, low, hd.due)) { tufts_w[ii + 1u] = tuft_make(ci, FAR, hd.reach + 8.0); }
}
fn cell_due(ii: u32, ci: vec2i, n_side: i32, low: vec2i, due: i32) -> bool {
    if (due != 0) {
        let old = low - vec2i((due & 0xffff) - 32768, ((due >> 16u) & 0xfff) - 2048);
        let held = all(ci >= old) && all(ci < old + vec2i(n_side));
        if (held && ((i32(ii) / n_side) & 7) != ((due >> 28u) & 7)) { return false; }
    }
    return true;
}
// The tuft of a cell, `mul` cells of the near lattice wide (1, or FAR), if it lies within `reach`.
fn tuft_make(ci: vec2i, mul: i32, reach: f32) -> Tuft {
    var out: Tuft;
    out.a = vec4f(0.0, 0.0, 0.0, -1.0);
    out.b = vec4f(0.0, 1.0, 0.0, 0.0);
    // The grass lattice lives on the camera's cube face (see Planets.grass),
    // so tufts stay put on the planet as the camera moves.
    if ((body_flags(0u) & 2u) == 0u) { return out; }
    let node = PL.grass;
    g_mtn_off = (node.info & 0x2000u) != 0u;
    // offset from the lattice origin cell (the origin is snapped so it rarely moves; the
    // camera's offset from it rides in the node's two morph fields)
    let go = ci * mul - PL.grass_cell.xy;
    let h0 = hash3(vec3i(ci, PL.grass_cell.w), select(0x6a55u, 0x7f31u, mul > 1));
    let jitter = vec2f(f32(h0 & 0xffffu), f32(h0 >> 16u)) / 65535.0;
    let sp = sphere_point(node.uv0, node.info & 7u, (vec2f(go) + jitter * f32(mul)) * node.half);
    var off = sp.off * PL.bodies[0].center.w;
    var wp = wpos_add(WPos(node.pos_i, node.pos_f), off);
    let rot = body_rot(0u);
    var flat = node.center_rel + rot * off;
    let dist = length(flat.xz);
    // (the vertex shader leaves out the tufts that are too far this frame; here with room to spare, for the camera
    // comes nearer before the cell is worked out again)
    if (dist > reach || (mul == 1 && !tuft_kept(ci, tuft_keep(dist) + 0.3)) || (mul > 1 && dist < G.misc.y * 0.45 - 8.0)) { return out; }
    // (nothing grows on built or paved ground: known from the terrain edits alone, before the heights, the dear part)
    var grows = grass_mask(0u, wp);
    var mown = false;
    var crop = -1;
    var field = false;
    var rim = 1.0;
    var margin = false;
    var row = vec3f(0.0);
    if (grows <= 0.0 && biome_mode(0u)) {
        // a field: its plants stand in the drill rows, thinly on the headland
        let f = crop_ground(0u, wp);
        crop = f.crop;
        field = crop >= 0;
        // (the crop ends raggedly, and the wild grass of the margin runs in among its last plants)
        let run = f.edge + 3.6 * vnoise_d(vec2f(ci & vec2i(0xffff)) * f32(mul) * 0.045, 67u).x + 2.0 * vnoise_d(vec2f(ci & vec2i(0xffff)) * f32(mul) * 0.16, 68u).x;
        rim = smoothstep(-0.5, 5.5, run) * (0.85 + 0.15 * rand_u(h0 + 34u));
        if (field && crop != 4 && rand_u(h0 + 33u) > smoothstep(-0.2, 2.6, run)) { crop = 4; margin = true; }
        if (crop >= 0 && crop != 4) {
            if (rand_u(h0 + 31u) > smoothstep(0.0, 2.0, f.edge + 1.5 * vnoise_d(vec2f(ci & vec2i(0xffff)) * f32(mul) * 0.045, 67u).x + 0.7 * vnoise_d(vec2f(ci & vec2i(0xffff)) * f32(mul) * 0.12, 66u).x) || (mul > 1 && (crop == 1 || crop == 2 || crop == 7))) { return out; }
            // the sprayer's wheels keep two tracks open, every 12 m (as entity.wgsl crop_rows paints them)
            let tl = fract(f.across / 12.0) * 12.0;
            if ((crop <= 1 || crop == 7) && min(abs(tl - 5.0), abs(tl - 6.9)) < 0.24) { return out; }
            if (crop == 7) {
                row = rot * f.along;
                // (a cut field's rim says how much loose straw lies here: the windrows of entity.wgsl crop_rows, every 6 m)
                rim = smoothstep(0.50, 0.90, abs(fract(f.across / 6.0) * 2.0 - 1.0) + 0.12 * (rand_u(h0 + 35u) - 0.5));
            }
            off += f.to_row;
            wp = wpos_add(wp, f.to_row);
            flat += rot * f.to_row;
            grows = 1.0;
        }
    }
    if (crop == 4) {
        crop = -1; // a pasture: the meadow grass, grazed short of its best
        grows = select(1.0, 1.15, margin); // (no beast grazes the strip along a field: it stands as high as the meadow outside)
    } else if (grows <= 0.0) {
        // (some way further than they are drawn, as above)
        if (mul > 1 || dist > MOWN_FAR + 6.0) { return out; }
        grows = mown_ground(0u, wp);
        if (grows < 0.5) { return out; }
        grows = 1.0;
        mown = true;
    }
    // The height here, then four for the slope, 0.6 m away, with this spot's shape multipliers: finding them is the dear
    // part. In a loop, not written out: the driver puts the whole of the terrain in at every call, and with five of them
    // this small shader was the one that took longest to compile.
    let t1 = tangent_x(sp.dir);
    let t2 = cross(sp.dir, t1);
    var side = array<vec3f, 5>(vec3f(0.0), -t1, t1, -t2, t2);
    var hs = array<f32, 5>();
    var sq: ShapeQ;
    for (var i = 0; i < 5; i++) {
        var at = wp;
        if (i > 0) { at = wpos_add(wp, side[i] * 0.6); }
        hs[i] = terrain_height_share(0u, at, sp.dir, i == 0, &sq);
    }
    let h = hs[0];
    let nb = normalize(sp.dir * 1.2 + t1 * (hs[1] - hs[2]) + t2 * (hs[3] - hs[4]));
    let slope = 1.0 - dot(nb, sp.dir);
    // the biome of this spot: how much grass there is, its colour and its height
    // (biome_here, with the climate kept for the season)
    var gcl = vec4f(0.0);
    var bs: BiomeSample;
    if (biome_mode(0u)) {
        gcl = climate_at(0u, wp, sp.dir, h);
        g_delta = delta_ground(0u, h);
        bs = biome_sample(0u, gcl, max(h - zero_level(0u), 0.0), slope);
        if (mown || bs.e.z > 0.0) {
            let k = lawn(0u, wp, bs);
            bs = lawn_ground(bs, k);
            if (mown) { grows = k.y; }
        }
    } else {
        bs = biome_none();
    }
    // (beside a brook it is green when the meadow is straw)
    var verge = 0.0;
    if (g_wl - body_sea(0u) > 0.5 && !mown && crop < 0 && h < g_wl + 3.6 && bs.a.w >= 0.0) {
        verge = brook_verge(wp, h - g_wl, slope, bs.e.w) * smoothstep(0.5, 3.0, g_wl - body_sea(0u)) * (1.0 - g_delta) * (1.0 - smoothstep(0.2, 0.5, bs.d.z)) * (1.0 - smoothstep(0.3, 0.6, bs.b.w));
        bs.a = vec4f(mix(bs.a.rgb, vec3f(0.94, 0.98, 0.70), 0.70 * verge), bs.a.w);
    }
    // (turf holds the crest of a brook's bank together and hangs over it: grass stands there down to the bare earth)
    let by_brook = select(0.0, smoothstep(0.5, 3.0, g_wl - body_sea(0u)) * (1.0 - g_delta) * (1.0 - smoothstep(1.6, 3.0, h - g_wl)), !mown && crop < 0);
    let dens_forest = select(forest_density_f(0u, wp, sp.dir, h, slope, bs.d.x), 0.0, mown);
    // under trees grass and herbs keep to the light gaps, in clumps, instead of a thin even sprinkle
    let glade = smoothstep(0.32, 0.58, fbm3(wp, 3, 4u, 2u, 6u) * 0.5 + 0.5);
    var amount = mix(1.0, 0.36 + 0.54 * glade, smoothstep(0.22, 0.62, dens_forest)) * (1.0 - smoothstep(0.13 + 0.02 * by_brook, 0.23 + 0.03 * by_brook, slope)) * grows;
    let tl = PL.bodies[0].biome0.zw;
    // (g_wl: the sea, or the river that runs here)
    amount *= smoothstep(g_wl + mix(1.0, 0.55, by_brook), g_wl + mix(2.5, 1.0, by_brook), h) * (1.0 - smoothstep(tl.x + 50.0, tl.y, climate_height(0u, h, sp.dir)));
    amount *= 0.6 + 0.5 * (fbm3(wp, 3, 6u, 2u, 5u) * 0.5 + 0.5);
    let bio = bs.a.w >= 0.0;
    if (bio) {
        // bare ground comes in patches (the same field terrain.wgsl bares the turf with), snow and rock carry none
        let pn = fbm3(wp, 3, 6u, 2u, 23u) * 0.275 + fbm3(wp, 5, 5u, 2u, 22u) * 0.225 + 0.5;
        let tb = bs.a.w * 1.4 - 0.2;
        // Dry grassland has no clean bare patches: tussocks stand a stride apart in the open soil, where the plants of
        // the turf (clump_of) have their middles; further off, where a card is a whole plant, one card in three.
        let dry_turf = smoothstep(1.10, 1.19, bs.a.r / max(bs.a.g, 0.05)) * smoothstep(0.06, 0.30, bs.a.w) * (1.0 - smoothstep(0.3, 0.7, bs.b.w));
        var tussock = 0.34 * dry_turf;
        if (mul == 1 && dry_turf > 0.0) { tussock = 0.85 * dry_turf * (1.0 - smoothstep(0.8, 1.3, distance(clump_of(ci, jitter).at, vec2f(ci) + jitter))); }
        // (where grass covers most of the ground its thin places are short turf, not bare soil)
        let sod = 0.80 * smoothstep(0.50, 0.70, bs.a.w) * (1.0 - dry_turf);
        amount *= max(max(1.0 - smoothstep(tb - 0.2, tb + 0.2, pn), tussock), sod) * (1.0 - smoothstep(0.3, 0.7, bs.d.z)) * (1.0 - smoothstep(0.4, 0.8, bs.e.y));
        // open water of the pools carries no grass (reeds stand in the shallow rim), and where heather
        // or sage covers the ground the grass is thin (the same fields terrain.wgsl paints them with)
        if (bs.e.z > 0.0) {
            // (a bog's grass stands in tussocks on the crowns of its hummocks, with bare moss between: terrain.wgsl, `peaty`. Thin
            // and even it was stubble)
            let boggy = smoothstep(0.09, 0.24, bs.e.z) * smoothstep(1.06, 1.18, bs.a.r / max(bs.a.g, 0.05));
            if (boggy > 0.0) {
                let crown = 1.34 * smoothstep(-0.02, 0.28, hummocks(wp).x + 0.10 * (rand_u(h0 + 41u) - 0.5));
                // (none at all in the hollows: the few that stood there were stumps)
                amount *= mix(1.0, select(0.0, crown, crown > 0.30), boggy);
            }
            let pq = pool_field(wp, fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5, fbm3(wp, 5, 5u, 2u, 22u) * 0.5 + 0.5);
            amount *= 1.0 - (1.0 - 0.15 * pq.y) * smoothstep(0.80 - 0.5 * bs.e.z, 0.83 - 0.5 * bs.e.z, pq.x) * (1.0 - smoothstep(0.02, 0.07, slope));
        }
        if (bs.f.w > 0.0) {
            let st = 0.5 + (0.5 - bs.f.w) * 0.6;
            // (on a bog sedge comes up through the heather: without it the moss there lay as a bare carpet)
            amount *= 1.0 - mix(0.75, 0.25, max(0.8 * dry_turf, smoothstep(0.04, 0.14, bs.e.z))) * smoothstep(st - 0.05, st + 0.05, (fbm3(wp, 5, 8u, 2u, 21u) * 0.5 + 0.5) * 0.55 + (fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5) * 0.25 + 0.1);
        }
    }
    amount = max(amount, verge * (0.80 + 0.40 * rand_u(h0 + 26u)));
    // in the open every cell carries a tuft (thin places get shorter grass, not bare cells)
    if (crop < 0 && rand_u(h0) > amount * mix(1.7, 1.0, smoothstep(0.22, 0.62, dens_forest))) { return out; }
    // (on the bare side of a bank a thin place has no grass at all: a few short blades stood there like claws cut from paper)
    if (by_brook > 0.3 && amount < 0.62 * smoothstep(0.03, 0.10, slope)) { return out; }
    if (crop >= 0) { amount = 1.0; }
    // stored in the camera's tangent frame (x, height, z), like G.cam_pos
    var packed = amount;
    if (bio) {
        // amount, tint and height share the one free float (quantised with a random offset, so no steps show)
        let dz = vec4f(rand_u(h0 + 21u), rand_u(h0 + 22u), rand_u(h0 + 23u), rand_u(h0 + 24u));
        let qc = vec3u(clamp(bs.a.rgb * (31.0 / 1.5) + dz.xyz, vec3f(0.0), vec3f(31.0)));
        let qh = u32(clamp((bs.c.w - 0.3) * (3.0 / 1.4) + dz.w, 0.0, 3.0));
        packed = f32(u32(clamp(amount, 0.0, 1.98) * 64.0) | (qc.x << 7u) | (qc.y << 12u) | (qc.z << 17u) | (select(qh, 0u, mown) << 22u));
        if (crop >= 0) { packed = f32(64u | (u32(crop) << 7u) | (u32(rim * 31.0) << 12u) | (3u << 22u)); }
    }
    // (a field is drawn as a sheet of soil that lies up to a hand over the ground, draw.rs draw_patch_ex; the grass of a
    // pasture and of the margins stands clear of the ground's coarser mesh, which hid the feet of it all)
    out.a = vec4f(flat + rot * (sp.dir * (h + select(select(0.0, 0.17, field), 0.12, crop >= 0))) + G.cam_pos.xyz, packed);
    // the season of this place, as terrain.wgsl works it out for the ground under it and veg.wgsl for the plants
    season_set(sp.dir.y, place_temp(biome_mode(0u), gcl.x, sp.dir.y));
    if (biome_mode(0u)) {
        let tdry = g_sea_dry * tropical_dry_share(gcl.y);
        g_sea.z = max(g_sea.z, 0.85 * tdry);
        g_sea.w = min(g_sea.w, 1.0 - 0.25 * tdry);
        g_sea.z *= 1.0 - 0.45 * verge;
    }
    let qs = vec4u(clamp(g_sea * vec4f(127.75, 31.0, 31.0, 62.0) - vec4f(0.0, 0.0, 0.0, 31.0) + 0.5, vec4f(0.0), vec4f(511.0, 31.0, 31.0, 31.0)));
    let nr = rot * nb;
    var clump = 0.0;
    if (mul == 1) {
        let c = clump_of(ci, jitter);
        let m = sphere_point(node.uv0, node.info & 7u, (c.at - vec2f(PL.grass_cell.xy)) * node.half);
        let v = (rot * (off - m.off * PL.bodies[0].center.w)).xz;
        // (stubble keeps the way its rows run instead)
        let w = select(v, row.xz, crop == 7);
        let a = u32(fract(atan2(w.y, w.x) / 6.2831853 + 1.0) * 128.0) & 127u;
        clump = f32(u32(clamp(length(v) / 0.95, 0.0, 1.0) * 63.0) | (a << 6u) | ((c.seed & 0x1ffu) << 13u) | select(0u, 1u << 22u, rand_u(h0 + 25u) < smoothstep(0.10, 0.45, dens_forest)) | select(0u, 1u << 23u, mown || crop >= 0));
    } else if (crop >= 0) { clump = 8388608.0; }
    out.b = vec4f(nr.x, f32(qs.x | (qs.y << 9u) | (qs.z << 14u) | (qs.w << 19u)), nr.z, clump);
    return out;
}

// The heights of the ground round the camera, for the herds that run over it (common.wgsl HG_AT). Worked out anew
// only when the camera has gone some way or the ground has changed (renderer.rs).
@group(3) @binding(0) var<storage, read_write> herd_w: array<f32>;
@compute @workgroup_size(64)
fn herd_ground(@builtin(global_invocation_id) gid: vec3u) {
    let head = HG_AT * 16u;
    if (gid.x >= HG_N * HG_N) { return; }
    let first = round(G.cam_pos.xz / HG_STEP) * HG_STEP - HG_STEP * f32(HG_N / 2u);
    if (gid.x == 0u) {
        herd_w[head] = first.x;
        herd_w[head + 1u] = first.y;
        herd_w[head + 2u] = f32(body_flags(0u) >> 1u & 1u);
    }
    g_mtn_off = (PL.grass.info & 0x2000u) != 0u;
    let q = first + vec2f(f32(gid.x % HG_N), f32(gid.x / HG_N)) * HG_STEP;
    // the point of the datum under this post (the frame's origin lies on it, bar rounding)
    let rad = G.planet.w;
    let c = G.planet.xyz + G.cam_pos.xyz;
    let top = c.y + rad;
    let base = vec3f(q.x, select(top, 0.0, abs(top) < 1.0) - dot(q - c.xz, q - c.xz) / (2.0 * rad), q.y);
    let up = normalize(base - c);
    let h = terrain_height(0u, wpos_from_rel(0u, base - G.cam_pos.xyz), up * body_rot(0u));
    herd_w[head + 16u + gid.x] = base.y + h * up.y;
}

// What the prep pass stored in a tuft's fourth float: on bodies with biomes the amount shares it
// with the biome's grass tint and blade height.
struct TuftBio { amount: f32, tint: vec3f, tall: f32 };
fn tuft_unpack(w: f32) -> TuftBio {
    if (w < 0.0 || !biome_mode(0u)) { return TuftBio(w, vec3f(1.0), 1.0); }
    let u = u32(w);
    return TuftBio(f32(u & 127u) / 64.0, vec3f(f32((u >> 7u) & 31u), f32((u >> 12u) & 31u), f32((u >> 17u) & 31u)) * (1.5 / 31.0), 0.3 + f32((u >> 22u) & 3u) * (1.4 / 3.0));
}

// Seed of the tuft in a cell of the world (see tuft_cell): seeding from the slot or the instance reshuffles
// every blade as the player walks.
fn tuft_seed(cell: vec2i) -> u32 { return hash3(vec3i(cell, PL.grass_cell.w), 0x51edu); }

// ------------------------------------------------------------------ what is in view
// The list, by draw: blades close by, under-layer cards, the far sward, blades further off (must match renderer.rs)
const LIST_CARDS: u32 = 8192u;
const LIST_FAR: u32 = LIST_CARDS + 65536u;
const LIST_MID: u32 = LIST_FAR + 65536u;
const LIST_EDGE: u32 = 20u; // (the grid has 600 x 600 cells at most: a tuft's number fits in 19 bits)
@group(3) @binding(0) var<storage, read> tufts_g: array<Tuft>;
@group(3) @binding(1) var<storage, read> far_g: array<Tuft>;
@group(3) @binding(2) var<storage, read_write> list_w: array<u32>;
@group(3) @binding(3) var<storage, read_write> args_w: array<atomic<u32>>; // four draws: vertices, instances, first vertex, first instance

fn in_view(rel: vec3f, r: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let pl = G.frustum[i];
        if (dot(pl.xyz, rel) + pl.w < -r) { return false; }
    }
    return true;
}

// How far the stand of grass goes on from tuft `ii` towards the sun, by the step that leaves it (0: further than it
// matters). Read from the tufts that lie that way, once for a tuft in view; it rides on the tuft's number in the list.
fn stand_edge(ii: u32, dist: f32) -> u32 {
    // (only a low sun shines in from the side; the edge is lost in the meadow some way off, tuft by tuft)
    if (G.sun_dir.y > 0.7 || dist > 30.0 + 14.0 * f32((ii * 7919u) & 63u) / 63.0) { return 0u; }
    let node = PL.grass;
    // (a step of a metre towards the sun, in cells of the lattice on the cube face: see sphere_point)
    let face = node.info & 7u;
    let t0 = tan(node.uv0 * 0.78539816);
    let c0 = face_n(face) + face_u(face) * t0.x + face_v(face) * t0.y;
    let up = c0 / length(c0);
    let sun = G.sun_dir.xyz * body_rot(0u);
    let w = normalize(sun - up * dot(sun, up) + vec3f(1e-5));
    let d = w - c0 * dot(w, face_n(face));
    let per_m = length(c0) * vec2f(dot(d, face_u(face)), dot(d, face_v(face))) / (1.0 + t0 * t0) / SPACING;
    let n = grass_side();
    let low = grass_low(n);
    let cell = slot_cell(ii, n, low);
    var step_m = array<f32, 5>(0.5, 1.1, 1.9, 3.0, 4.5);
    for (var k = 0; k < 5; k++) {
        let c = cell + vec2i(round(per_m * step_m[k]));
        if (any(c < low) || any(c >= low + n)) { return 0u; }
        let s = ((c % n) + n) % n;
        let t = tufts_g[s.y * n + s.x];
        if (t.a.w < 0.0 || (tuft_mown(t.b.w) && tuft_crop(t) < 0)) { return u32(k + 1) << LIST_EDGE; }
    }
    return 0u;
}
// The number of a tuft in the list, and how far its stand goes on towards the sun (metres).
fn list_tuft(e: u32) -> u32 { return e & ((1u << LIST_EDGE) - 1u); }
fn list_edge(e: u32) -> f32 {
    var m = array<f32, 6>(1e3, 0.25, 0.8, 1.5, 2.45, 3.75);
    return m[min(e >> LIST_EDGE, 5u)];
}

@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) gid: vec3u) {
    let ii = gid.x + gid.y * 65535u * 64u;
    let n = grass_side();
    if (ii >= u32(n * n)) { return; }
    let tuft = tufts_g[ii];
    if (tuft.a.w < 0.0) { return; }
    let rel = tuft.a.xyz + vec3f(0.0, 0.3, 0.0) - G.cam_pos.xyz;
    let dist = length(rel.xz);
    if (dist > G.misc.y || !in_view(rel, 1.0)) { return; }
    let d3 = length(rel);
    let mown = tuft_mown(tuft.b.w) && tuft_crop(tuft) < 0;
    if (mown && d3 > MOWN_FAR) { return; }
    var edge = 0u;
    if (!mown) { edge = stand_edge(ii, d3); }
    // (the cards stand under every tuft, kept or thinned)
    if (d3 < G.misc.y * 0.38) { list_w[LIST_CARDS + min(atomicAdd(&args_w[5], 1u), 65535u)] = ii | edge; }
    if (!tuft_kept(tuft_cell(ii), tuft_keep(dist) + 0.15)) { return; }
    if (mown && d3 > NEAR_BLADES) { return; }
    if (d3 < SMOOTH_BLADES) { list_w[min(atomicAdd(&args_w[1], 1u), LIST_CARDS - 1u)] = ii | edge; } else { list_w[LIST_MID + atomicAdd(&args_w[13], 1u)] = ii | edge; }
}
@compute @workgroup_size(64)
fn gather_far(@builtin(global_invocation_id) gid: vec3u) {
    let hd = far_head(far_g[0]);
    let ii = gid.x;
    if (ii >= u32(hd.n * hd.n)) { return; }
    let tuft = far_g[ii + 1u];
    if (tuft.a.w < 0.0) { return; }
    let rel = tuft.a.xyz + vec3f(0.0, 0.3, 0.0) - G.cam_pos.xyz;
    if (far_rise(length(rel.xz), hd.reach) <= 0.02 || !in_view(rel, 1.8)) { return; }
    list_w[LIST_FAR + min(atomicAdd(&args_w[9], 1u), 65535u)] = ii;
}

// ------------------------------------------------------------------ blades
@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) li: u32) -> VOut { 
    // (the long blades by the smooth strip of 33 vertices, the short ones by 15)
    if (vid < BLADES * 33u) { return blade_vertex(vid / 33u, vid % 33u, list[li], 33u); }
    let u = vid - BLADES * 33u;
    // (where each blade is seen by itself they are fewer and bend in four steps: in two they were bent wire)
    let nv = select(15u, 21u, open_floor(tufts[list_tuft(list[li])]));
    if (u >= (UNDER * 15u / nv) * nv) { var o: VOut; o.clip = vec4f(0.0, 0.0, -2.0, 1.0); return o; }
    return blade_vertex(BLADES + u / nv, u % nv, list[li], nv);
}
@vertex
fn vs_mid(@builtin(vertex_index) vid: u32, @builtin(instance_index) li: u32) -> VOut { return blade_vertex(vid / 9u, vid % 9u, list[LIST_MID + li], 9u); }

// Grass too thin to close over its ground (under trees, on poor soil), where every blade stands in plain sight.
fn open_floor(t: Tuft) -> bool {
    if (t.a.w < 0.0 || tuft_mown(t.b.w)) { return false; }
    return tuft_clump(t.b.w).wood || tuft_unpack(t.a.w).amount < 0.35;
}

// nv: vertices a blade has: quads of six and a tip of three
fn blade_vertex(blade: u32, k: u32, entry: u32, nv: u32) -> VOut {
    let ii = list_tuft(entry);
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0); // culled by default
    let tuft = tufts[ii];
    var tb = tuft_unpack(tuft.a.w);
    let amount = tb.amount;
    if (amount < 0.0) { return o; }
    let crop = tuft_crop(tuft);
    if (crop >= 0) { tb.tint = vec3f(1.0); tb.tall = 1.0; }
    let p = tuft.a.xz;
    let h = tuft.a.y;
    let n = tuft_normal(tuft);
    let sea = tuft_season(tuft);
    var cb = tuft_clump(tuft.b.w);
    if (crop >= 0) { cb.mown = false; }
    let keep = tuft_keep(length(p - G.cam_pos.xz));
    let h0 = tuft_seed(tuft_cell(ii));
    o.card = 0u;
    o.form = 0.0;
    let under = blade >= BLADES;
    let away = length(vec3f(p.x, h, p.y) - G.cam_pos.xyz);
    let stubble = crop == 7;
    if (under && ((crop >= 0 && !stubble) || cb.mown || away > UNDER_TO)) { return o; }
    // fewer, wider blades with distance
    let active_blades = u32(mix(2.0, f32(BLADES) + 0.5, smoothstep(0.25, 0.8, keep)));
    if (!under && blade >= active_blades) { return o; }
    // dry country grows bunchgrass: full in the middle of the plant, bare between plants
    let bunch = bunch_of(tb.tint);
    let bseed = h0 + blade * 7919u;
    if (rand_u(bseed + 20u) < bunch * smoothstep(0.35, 0.9, cb.d)) { return o; }
    // a plant's flowering stems stand over its leaves from early summer until winter breaks them
    var culm = !cb.mown && blade == 0u && rand_u(bseed + 14u) < (0.20 + 0.75 * cb.hue * cb.tall + 0.42 * smoothstep(0.35, 0.95, amount) * (1.0 - bunch) * select(1.0, 0.0, cb.wood)) * smoothstep(0.6, 1.1, sea.x) * (1.0 - smoothstep(2.9, 3.6, sea.x)) * smoothstep(0.35, 0.8, amount);
    if (crop >= 0) { culm = crop == 0; }
    // blades of one tuft share a root and splay outwards, and lean with their clump
    // (the leaves of a planted row's plants stand round in a ring)
    let ang = select(rand_u(bseed) * 6.283, 6.283 * rand_u(h0 + 51u) + 2.4 * f32(blade) + 0.5 * rand_u(bseed), crop >= 0);
    let lay = select(0.35 + 0.9 * cb.d, 0.0, crop >= 0);
    var dir = normalize(vec2f(cos(ang), sin(ang)) + cb.out * lay + vec2f(1e-3, 0.0));
    if (crop == 0) {
        // (where a storm has laid the grain, all of it lies the way the wind went, turning slowly over the field: stalks
        // fallen each its own way crossed each other like hatching)
        let way = 0.34 + 1.3 * vnoise_d(p * 0.035 + 11.0, 66u).x;
        dir = normalize(mix(dir, vec2f(cos(way), sin(way)), min(crop_stand(crop, p).y * 2.2, 0.72)));
    }
    let perp = vec2f(-dir.y, dir.x);
    var root = p + vec2f(cos(ang), sin(ang)) * (0.02 + 0.20 * rand_u(bseed + 1u)); // spread over the cell: a sward, with the clumping left to height and colour
    let patch_n = vnoise_d(p * 0.35, 33u).x * 0.5 + 0.5;
    let r2 = rand_u(bseed + 2u);
    var height = (0.16 + 0.50 * r2) * mix(0.45, 1.0, keep) * (0.45 + 0.75 * amount) * (0.6 + 0.8 * patch_n) * tb.tall * PL.bodies[0u].tint_a.w * sea.w // (tint_a.w: the body's flora grass_height dial, 1 by default)
        * (0.62 + 0.72 * cb.tall) * (1.18 - 0.42 * cb.d);
    let r3 = rand_u(bseed + 3u);
    // most blades arch, the long ones nod
    var lean = 0.18 + 0.60 * r3 + 0.55 * r2 * r3;
    var width = (0.0045 + 0.0060 * rand_u(bseed + 4u)) * (0.75 + 0.5 * cb.hue) * (1.0 + (1.0 - keep) * 2.5);
    // (a real blade is four to eight millimetres wide; further off fewer and wider ones stand for many)
    width *= mix(0.48, 1.0, smoothstep(2.0, 13.0, length(vec3f(p.x, h, p.y) - G.cam_pos.xyz)));
    // A meadow in good heart closes over its soil: no short blades among the long ones.
    let lush = select(smoothstep(0.35, 0.95, amount) * (1.0 - bunch), 0.0, cb.wood || cb.mown || crop >= 0);
    height *= 1.0 + lush * (1.05 - 0.60 * r2);
    // (a short blade of a tussock is a thin one: as wide as the long ones it was a stump cut off square)
    if (crop < 0 && !cb.mown) { width *= mix(1.0, mix(0.45, 1.0, smoothstep(0.10, 0.42, height)), bunch); }
    if (culm) { height = height * 1.25 + 0.16 * tb.tall * sea.w; lean *= 0.35; width *= 0.42; }
    // (however rich the meadow, its grasses flower at about a man's hip, not over his head)
    let most = 0.95 * tb.tall * PL.bodies[0u].tint_a.w * sea.w;
    if (crop < 0 && !cb.mown && bunch < 0.5 && height > 0.6 * most) { height = most * (0.6 + 0.4 * (1.0 - exp(-(height / most - 0.6) * 2.5))); }
    let wood = cb.wood && !cb.mown && crop < 0;
    if (wood && !culm) {
        // under trees grass is soft and thin and hangs over: it reaches for light, not for height
        width *= 0.62;
        lean = 0.55 + 0.75 * r3;
        height *= 1.12;
    }
    var lying = false;
    if (under) {
        root = p + (vec2f(rand_u(bseed + 1u), rand_u(bseed + 5u)) - 0.5) * SPACING * 1.15;
        height = (0.07 + 0.17 * r2 * r2 + 0.06 * r3) * (0.55 + 0.6 * amount) * (0.7 + 0.6 * patch_n) * mix(1.0, tb.tall, 0.6) * mix(1.0, sea.w, 0.6) * (1.0 - smoothstep(UNDER_FROM, UNDER_TO, away));
        height *= 1.0 + 1.30 * lush;
        lean = 0.35 + 0.95 * r3;
        if (nv == 21u) {
            // on open ground they come up in small tufts, seven blades from one foot, leaning out all round it
            let foot = h0 + ((blade - BLADES) / 7u) * 15731u;
            root = p + (vec2f(rand_u(foot + 71u), rand_u(foot + 72u)) - 0.5) * SPACING * 1.15 + vec2f(cos(ang), sin(ang)) * 0.012 * rand_u(bseed + 6u);
            height *= 0.75 + 0.6 * rand_u(foot + 73u);
            lean = 0.20 + 0.75 * r3;
        }
        width = (0.0010 + 0.0013 * rand_u(bseed + 4u)) * (1.0 + 0.55 * lush);
        width = max(width, away * 0.00085 * lush);
        // Last year's grass lies between the living: a mat of pale straw every way across, a finger deep.
        lying = !cb.wood && rand_u(bseed + 40u) < 0.36;
        if (lying) {
            height = (0.12 + 0.24 * r2) * (0.6 + 0.5 * amount) * mix(1.0, tb.tall, 0.5) * (1.0 - smoothstep(UNDER_FROM, UNDER_TO, away));
            width = max(0.0013 + 0.0015 * r3, away * 0.0011);
        }
    }
    if (cb.mown) {
        // all cut to one height, evenly spread, sinking into the turf where the blades end
        root = p + (vec2f(rand_u(bseed + 1u), rand_u(bseed + 5u)) - 0.5) * SPACING * 1.1;
        height = (0.030 + 0.024 * r2) * (0.75 + 0.35 * amount) * (1.0 - smoothstep(NEAR_BLADES * 0.6, NEAR_BLADES, length(p - G.cam_pos.xz)));
        lean = 0.25 + 0.9 * r3;
        width = 0.0022 + 0.0018 * rand_u(bseed + 4u);
    }
    // (and weighs down the grass of a meadow)
    height *= 1.0 - 0.35 * smoothstep(0.02, 0.20, G.snowpack.x);
    // (snow lies on the turf of a town's lawns, whose ground it does not raise: terrain.wgsl snow_lift)
    if (cb.mown) { height *= 1.0 - smoothstep(0.01, 0.05, G.snowpack.x); }
    if (crop >= 0) {
        let k = crop_look(crop);
        root = p + vec2f(cos(ang), sin(ang)) * k.spread * sqrt(rand_u(bseed + 1u));
        let st = crop_stand(crop, p);
        height = (k.h + k.dh * (r2 - 0.35)) * st.x * crop_rim(tuft) * mix(0.8, 1.0, keep) * select(1.0, 1.32, crop == 0 && blade < 3u && oats(h0));
        lean = k.lean * (0.5 + r3) + 0.42 * st.y;
        width = k.w * (0.8 + 0.5 * rand_u(bseed + 4u)) * (1.0 + (1.0 - keep) * 2.0);
        // (never thinner than about half a pixel)
        width = max(width, length(vec3f(root.x, h, root.y) - G.cam_pos.xyz) * 0.00050);
        if (stubble) {
            // What the reaper leaves: stiff hollow stalks cut off square at one height, a hand high, close together in the
            // drill rows (17 cm apart, crop_ground), and between them the straw and chaff that fell.
            let side = f32(i32(rand_u(bseed + 5u) * 3.0) - 1) * 0.17;
            root = p + cb.out * ((rand_u(bseed + 1u) - 0.5) * SPACING * 1.1) + vec2f(-cb.out.y, cb.out.x) * (side + 0.028 * (rand_u(bseed + 6u) - 0.5));
            let sunk = select(1.0, 1.0 - smoothstep(UNDER_FROM, UNDER_TO, away), under);
            height = (0.105 + 0.035 * r2 + 0.03 * vnoise_d(p * 0.31 + 7.7, 64u).x) * select(1.0, 0.45, r3 > 0.86) * sunk;
            lean = 0.05 + 0.40 * r3 * r3;
            lying = under && rand_u(bseed + 40u) < mix(0.22, 0.85, straw_lies(tuft));
            if (lying) {
                root = p + (vec2f(rand_u(bseed + 1u), rand_u(bseed + 5u)) - 0.5) * SPACING * 1.15;
                height = (0.06 + 0.30 * r2 * r2) * sunk;
            }
        }
    }
    // strip layout: quads from the root up, then the tip
    var t = 1.0;
    var s = 0.0;
    var seg_t = array<f32, 7>(0.0, 0.20, 0.40, 0.58, 0.75, 0.89, 1.0);
    if (nv == 33u && !culm) { seg_t = array<f32, 7>(0.0, 0.15, 0.31, 0.48, 0.66, 0.84, 1.0); }
    if (nv == 21u) { seg_t = array<f32, 7>(0.0, 0.25, 0.50, 0.75, 1.0, 1.0, 1.0); }
    if (nv == 15u) { seg_t = array<f32, 7>(0.0, 0.40, 0.75, 1.0, 1.0, 1.0, 1.0); }
    if (nv == 9u) { seg_t = array<f32, 7>(0.0, 0.55, 1.0, 1.0, 1.0, 1.0, 1.0); }
    let quads = (nv - 3u) / 6u;
    if (stubble) { seg_t[quads] = 0.97; } // (cut square)
    if (k < quads * 6u) {
        let q = k / 6u;
        let c = k % 6u;
        let upper = c == 2u || c == 3u || c == 5u;
        t = seg_t[q + select(0u, 1u, upper)];
        s = select(-1.0, 1.0, c == 1u || c == 4u || c == 5u);
    } else if (k < nv - 1u) {
        t = seg_t[quads];
        s = select(-1.0, 1.0, k == nv - 2u);
    }
    // the outline: widest a little above the root, drawn out to a point
    var w = width * (1.0 - t * t * 0.85) * (0.80 + 0.45 * t);
    if (stubble) { w = width; }
    // (a blade that all but touches the eye is a beam across the picture: it thins away)
    w *= smoothstep(0.10, 0.55, away - 0.4 * height);
    var th = t;
    if (culm) {
        // (where the seed head begins and its half-width: an ear of grain is a hand's breadth, short and dense)
        // (a wild grass's is a finger long and no wider than a pencil unless it is a loose panicle)
        let loose = f32(h0 & 3u) / 3.0;
        let ear = select(0.90 - 0.12 * cb.hue - 0.06 * loose, 0.86, crop == 0);
        let far_w = 1.0 + (1.0 - keep) * 2.0;
        let ear_w = select(mix(0.0021, 0.0068, loose) * (0.8 + 0.4 * r3) * min(tb.tall + 0.3, 1.2), 0.0052 + 0.0022 * r3, crop == 0) * far_w;
        // (a stalk never gets thinner than about a pixel, or its seed head would hang in the air)
        w = max(width, length(vec3f(root.x, h, root.y) - G.cam_pos.xyz) * 0.00050);
        if (nv == 33u) {
            if (k < 18u) {
                t = t * ((ear + 0.06) / 0.58);
            } else if (k < 24u) {
                // the seed head: a card the fragment shader cuts into a panicle or a spike
                th = select(0.0, 1.0, t > 0.7);
                t = mix(ear, 1.0, th);
                w = ear_w;
                o.form = -1.0;
                o.card = h0;
            } else { return o; }
        } else if (k < 6u) {
            t = t * ((ear + 0.02) / 0.55);
        } else {
            w = select(0.0, ear_w, k < 8u);
            t = select(1.0, ear - 0.02, k < 8u);
        }
    }
    // bend: own curvature plus gusty wind
    let time = G.cam_pos.w;
    let gust = wind_gust(p, time);
    let wind = ((sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.5 + sin(time * 3.1 + p.x * 0.9 + f32(blade)) * 0.2) * (0.35 + 0.65 * gust) + 0.1 + 1.0 * gust) * G.fog.w * select(1.0, 0.1, stubble);
    let bend = dir * lean * t * t + vec2f(1.0, 0.35) * wind * 0.22 * t * t;
    // (a blade is flat, a stem and its seed head are round: they show the same width from every side)
    let to = root - G.cam_pos.xz;
    let across = select(perp, vec2f(-to.y, to.x) / max(length(to), 0.01), culm);
    var off = across * s * w + bend * height;
    var rise = height * (t - 0.38 * lean * t * t * t);
    // here and there a long blade or a stalk has snapped: from the break on it hangs
    let snapped = !under && crop < 0 && !cb.mown && nv == 33u && rand_u(bseed + 43u) < 0.10;
    if (snapped) {
        let at = 0.45 + 0.30 * rand_u(bseed + 44u);
        let past = max(t - at, 0.0);
        off += dir * height * past * 0.75;
        rise -= height * past * 1.45;
    }
    if (lying) {
        off = across * s * w + dir * height * t;
        rise = 0.008 + 0.045 * rand_u(bseed + 41u) * (1.0 - 0.6 * t) + height * 0.22 * r3 * t * (1.0 - t);
    }
    // (the root goes with the slope of the ground under the tuft)
    let gd = root - p;
    let wp = vec3f(root.x + off.x, h - (n.x * gd.x + n.z * gd.y) / max(n.y, 0.4) + rise, root.y + off.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(dir.x, 0.0, dir.y) * (0.25 + lean * t) + vec3f(across.x, 0.0, across.y) * s * 0.55);
    if (G.sun_dir.y < 0.7 && crop < 0 && !cb.mown && !cb.wood) { o.deep = sward_path(sward_top(amount, patch_n, tb.tall * sea.w, lush) - rise, list_edge(entry)); }
    // blades pressed over by a gust turn their paler, shinier face to the sky: the silver wave that crosses a meadow
    var c = grass_tinted(grass_albedo(p, bseed, t, sea, 1.0), tb.tint) * clump_tone(cb);
    // many a long blade is withering from its tip down, some have died where they stand
    if (!under && !culm && crop < 0 && !cb.mown) {
        let old = rand_u(bseed + 45u);
        let wilt = mix(1.05, 0.10, smoothstep(0.45, 1.0, old));
        c = mix(c, vec3f(0.235, 0.172, 0.092) * (0.75 + 0.5 * r3), 0.85 * smoothstep(wilt, wilt + 0.30, t));
    }
    // the seeds ripen from green to straw
    if (culm) { c = mix(c, mix(vec3f(0.112, 0.108, 0.056), vec3f(0.245, 0.205, 0.112), clamp(smoothstep(0.9, 1.9, sea.x) * 0.7 + 0.5 * bunch + 0.4 * (cb.tall - 0.5), 0.0, 1.0)), smoothstep(0.30, 0.72, t)); }
    if (lying) { c = mix(vec3f(0.128, 0.100, 0.058), vec3f(0.262, 0.216, 0.134), rand_u(bseed + 42u)) * (0.62 + 0.30 * r3); }
    if (cb.mown) { c = mown_tone(c); }
    if (wood) { c = wood_tone(c, bseed, t); }
    // (a thin tuft keeps last year's sheaths round its foot, and what light falls on it falls past it: dull, dark below)
    if (nv == 21u) { c = mix(c, vec3f(dot(c, vec3f(0.3, 0.6, 0.1))) * vec3f(1.02, 1.04, 0.66), 0.35) * mix(0.42, 0.88, smoothstep(0.0, 0.75, t)); }
    if (crop >= 0) { c = crop_color(crop_look(crop), p, bseed, t, crop_rim(tuft)) * select(vec3f(1.0), vec3f(0.62, 0.86, 0.62), crop == 0 && blade < 3u && oats(h0)); }
    // (straw on the ground: some still shines, some has lain in the rain and gone grey)
    if (stubble && lying) { c = mix(vec3f(0.150, 0.122, 0.078), vec3f(0.345, 0.280, 0.160), rand_u(bseed + 42u)); }
    o.color = c * (1.0 + 0.22 * gust * t * min(G.fog.w, 1.5));
    if (crop == 2) { o.form = LEAF_FORM + r3; } else if (o.form == 0.0 && !culm) { o.form = 0.02 + 0.96 * rand_u(bseed + 15u); }
    o.t = select(t, th, o.form < 0.0);
    o.side = s;
    return o;
}

// A mown lawn's blades are cut to their pale stems: duller than the meadow's (terrain.wgsl does the same to the turf under them).
fn mown_tone(c: vec3f) -> vec3f {
    let k = dot(c, vec3f(0.3, 0.6, 0.1));
    return mix(c, vec3f(k * 0.96, k * 1.07, k * 0.60), 0.78) * 0.85;
}
// Woodland grass: last year's dead blades stand and lie among the living, which are deeper and bluer than a meadow's in the shade.
fn wood_tone(c: vec3f, s: u32, t: f32) -> vec3f {
    let r = rand_u(s + 31u);
    if (r < 0.30) { return mix(vec3f(0.150, 0.112, 0.066), vec3f(0.262, 0.208, 0.130), r * 3.3) * (0.62 + 0.42 * t); }
    let k = dot(c, vec3f(0.3, 0.6, 0.1));
    return mix(c, k * mix(vec3f(0.62, 1.14, 0.44), vec3f(0.88, 1.08, 0.46), rand_u(s + 32u)), 0.62) * (0.62 + 0.34 * r);
}
// One plant is a shade yellower or bluer, paler or deeper than the next.
fn clump_tone(cb: ClumpBio) -> vec3f { return mix(vec3f(0.90, 0.98, 1.16), vec3f(1.16, 1.02, 0.80), cb.hue) * (0.84 + 0.32 * rand_u(cb.seed * 7u + 5u)); }

// ------------------------------------------------------------------ the far sward
@vertex
fn vs_far(@builtin(vertex_index) vid: u32, @builtin(instance_index) li: u32) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0);
    let hd = far_head(far[0]);
    let ii = list[LIST_FAR + li];
    let tuft = far[ii + 1u];
    var tb = tuft_unpack(tuft.a.w);
    if (tb.amount < 0.0) { return o; }
    let crop = tuft_crop(tuft);
    if (crop >= 0) { tb.tint = vec3f(1.0); tb.tall = 1.0; }
    let p = tuft.a.xz;
    let n = tuft_normal(tuft);
    let sea = tuft_season(tuft);
    let up = far_rise(length(p - G.cam_pos.xz), hd.reach);
    let h0 = hash3(vec3i(slot_cell(ii, hd.n, far_low(hd.n)), PL.grass_cell.w), 0x2d13u);
    let cseed = h0 + (vid / 6u) * 104729u;
    let c = vid % 6u;
    let s = select(-1.0, 1.0, c == 1u || c == 4u || c == 5u);
    let t = select(0.0, 1.0, c == 2u || c == 3u || c == 5u);
    // three cards round the clump, each facing its own way
    let ang = (f32(vid / 6u) + rand_u(h0)) * 1.0472;
    let perp = vec2f(cos(ang), sin(ang));
    let d = (vec2f(rand_u(cseed + 1u), rand_u(cseed + 2u)) - 0.5) * 0.9;
    let patch_n = vnoise_d(p * 0.35, 33u).x * 0.5 + 0.5;
    var height = 0.60 * (0.45 + 0.75 * tb.amount) * (0.6 + 0.8 * patch_n) * tb.tall * PL.bodies[0u].tint_a.w * sea.w * (0.45 + 0.9 * rand_u(cseed + 3u)) * up;
    if (crop >= 0) { let k = crop_look(crop); height = (k.h + k.dh * (rand_u(cseed + 3u) - 0.35)) * crop_stand(crop, p).x * crop_rim(tuft) * up * select(1.0, 1.22, crop == 0 && oats(cseed)); }
    height *= 1.0 - 0.35 * smoothstep(0.02, 0.20, G.snowpack.x);
    let time = G.cam_pos.w;
    let gust = wind_gust(p, time);
    let q = d + perp * s * (0.55 + 0.65 * rand_u(cseed + 6u)) + vec2f(1.0, 0.35) * (0.1 + gust) * G.fog.w * 0.2 * height * t;
    let wp = vec3f(p.x + q.x, tuft.a.y - (n.x * q.x + n.z * q.y) / max(n.y, 0.4) - 0.04 + height * t, p.y + q.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(-perp.y, 0.0, perp.x) * 0.2);
    let gk = gust * min(G.fog.w, 1.5) * (0.12 * t + 0.30 * (0.4 + 0.6 * t));
    let hue = rand_u(h0 + 5u);
    o.color = grass_tinted(grass_albedo(p, h0, 0.55, sea, 0.35), tb.tint) * mix(vec3f(0.95, 0.99, 1.08), vec3f(1.08, 1.01, 0.90), hue) * (0.86 + 0.28 * rand_u(cseed + 7u)) * (1.0 + gk * vec3f(1.0, 0.96, 0.72));
    if (crop >= 0) { o.color = crop_color(crop_look(crop), p, h0, 0.55, crop_rim(tuft)) * (1.0 + 0.5 * gk); }
    o.t = t;
    o.side = s;
    o.card = cseed | 1u;
    o.form = FAR_TEETH + floor(rand_u(cseed + 4u) * 5.0);
    return o;
}

@vertex
fn vs_card(@builtin(vertex_index) vid: u32, @builtin(instance_index) li: u32) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0); // culled by default
    o.card = 1u;
    let entry = list[LIST_CARDS + li];
    let ii = list_tuft(entry);
    let tuft = tufts[ii];
    var tb = tuft_unpack(tuft.a.w);
    let amount = tb.amount;
    if (amount < 0.0) { return o; }
    let crop = tuft_crop(tuft);
    if (crop >= 0) { tb.tint = vec3f(1.0); tb.tall = 1.0; }
    let p = tuft.a.xz;
    let h = tuft.a.y;
    let n = tuft_normal(tuft);
    let sea = tuft_season(tuft);
    let relc = vec3f(p.x, h + 0.1, p.y) - G.cam_pos.xyz;
    let h0 = tuft_seed(tuft_cell(ii));
    var cb = tuft_clump(tuft.b.w);
    if (crop >= 0) { cb.mown = false; }
    let fade = 1.0 - smoothstep(G.misc.y * 0.24, G.misc.y * 0.38, length(relc));
    if (fade <= 0.0) { return o; }
    let cv = vid;
    let cseed = h0 + (cv / 6u) * 104729u + 77u;
    let c = cv % 6u;
    let s = select(-1.0, 1.0, c == 1u || c == 4u || c == 5u);
    let t = select(0.0, 1.0, c == 2u || c == 3u || c == 5u);
    let ang = rand_u(cseed) * 6.283;
    let dir = vec2f(cos(ang), sin(ang));
    let perp = vec2f(-dir.y, dir.x);
    let d = (vec2f(rand_u(cseed + 1u), rand_u(cseed + 2u)) - 0.5) * (SPACING * 1.15);
    let patch_n = vnoise_d(p * 0.35, 33u).x * 0.5 + 0.5;
    var ch = (0.05 + 0.12 * rand_u(cseed + 3u) * rand_u(cseed + 6u)) * (0.55 + 0.6 * amount) * (0.7 + 0.6 * patch_n) * mix(0.35, 1.0, fade) * mix(1.0, tb.tall, 0.6) * mix(1.0, sea.w, 0.6);
    let lush = select(smoothstep(0.35, 0.95, amount) * (1.0 - bunch_of(tb.tint)), 0.0, cb.wood || cb.mown || crop >= 0);
    ch = mix(ch, ch * 1.25 + 0.075 * tb.tall * sea.w * (0.7 + 0.6 * patch_n) * mix(0.35, 1.0, fade), lush);
    let time = G.cam_pos.w;
    var wind = (sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.3 + 0.1 + 1.0 * wind_gust(p, time)) * G.fog.w;
    if (cb.mown) {
        ch = (0.026 + 0.022 * rand_u(cseed + 3u)) * (0.75 + 0.35 * amount) * (1.0 - smoothstep(MOWN_FAR * 0.6, MOWN_FAR, length(relc)));
        wind *= 0.2;
    }
    // (under a crop: leaves and lower stalks; rows of single plants have soil between them)
    if (crop >= 0) {
        if (crop == 2) { return o; }
        // (close by a card's row of teeth is a comb: there every stalk stands by itself)
        if (crop == 7 && rand_u(cseed + 9u) > smoothstep(7.0, 14.0, length(relc))) { return o; }
        let k = crop_look(crop);
        ch = k.h * select((0.55 + 0.35 * rand_u(cseed + 3u)) * crop_stand(crop, p).x, 0.75 + 0.3 * rand_u(cseed + 3u), crop == 7) * select(crop_rim(tuft), 1.0, crop == 7) * fade;
    }
    // (close by, thin grass is single blades alone, see blade_vertex: there a card is a comb however it is cut; they take
    // over one after the other as the short blades sink)
    if (crop < 0 && !cb.mown && rand_u(cseed + 9u) >= 2.0 * lush) {
        let far = smoothstep(UNDER_FROM, UNDER_TO, length(relc)) * 1.3;
        let first = rand_u(cseed + 10u);
        ch *= smoothstep(first, first + 0.3, far);
        if (ch < 0.004) { return o; }
    }
    let top = dir * (0.5 * rand_u(cseed + 4u) - 0.1) * ch + vec2f(1.0, 0.35) * wind * 0.03;
    // Where grass is thin (under trees, on stony ground) nothing hides a card's row of blades: it reads as a comb.
    // There a card is a small tuft of a few blades that open out from one foot.
    let sward = select(smoothstep(0.30, 0.75, amount) * select(1.0, 0.35, cb.wood) * step(rand_u(cseed + 8u), 0.55 * lush + smoothstep(UNDER_FROM, UNDER_TO, length(relc)) + select(0.0, 1.0, crop >= 0)), 1.0, cb.mown);
    let teeth = select(floor(mix(4.0, CARD_TEETH, sward) + 0.5), MOWN_TEETH, cb.mown);
    let half_w = select(0.085 * teeth / CARD_TEETH * mix(mix(0.55, 1.5, t), 1.0, sward), 0.055, cb.mown);
    let q = d + perp * s * half_w + top * t;
    // the root follows the slope of the ground under the tuft
    let wp = vec3f(p.x + q.x, h - (n.x * (d.x + perp.x * s * half_w) + n.z * (d.y + perp.y * s * half_w)) / max(n.y, 0.3) - 0.01 + ch * t, p.y + q.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(dir.x, 0.0, dir.y) * 0.35);
    if (G.sun_dir.y < 0.7 && crop < 0 && !cb.mown && !cb.wood) { o.deep = sward_path((sward_top(amount, patch_n, tb.tall * sea.w, lush) - ch * t) * fade, list_edge(entry)); }
    // (the cards are the sward from a few metres out: the gust's sheen must carry over them as a broad wave, or it
    // stops where the blades end; terrain.wgsl gust_far carries it on beyond them)
    let gk = wind_gust(p, time) * min(G.fog.w, 1.5) * (0.12 * t + 0.30 * (0.4 + 0.6 * t) * smoothstep(8.0, 35.0, length(relc)));
    o.color = grass_tinted(grass_albedo(p, cseed, 0.45, sea, 0.35), tb.tint) * clump_tone(cb) * (1.0 + gk * vec3f(1.0, 0.96, 0.72));
    o.t = t;
    o.side = s;
    o.card = cseed | 1u;
    o.form = teeth;
    if (cb.mown) { o.color = mown_tone(o.color); } else if (cb.wood && crop < 0) { o.color = wood_tone(o.color, cseed, 0.6); }
    if (crop >= 0) { o.color = crop_color(crop_look(crop), p, cseed, 0.45, crop_rim(tuft)) * (1.0 + 0.5 * gk); }
    return o;
}

// ------------------------------------------------------------------ material
// Blade colour: meadow-scale drift, per-blade variation, dry straw, pale tips.
// The biome's tint on a blade. In straw-coloured biomes most blades are cured: dead straw, not
// green blades seen through yellow glass.
fn grass_tinted(c: vec3f, tint: vec3f) -> vec3f {
    let dry = smoothstep(1.02, 1.30, tint.r / max(tint.g, 0.01));
    return mix(c * tint, vec3f(0.235, 0.190, 0.112) * (0.7 + 2.5 * c.g) * mix(vec3f(1.0), tint, 0.3), dry * 0.8);
}

// cured: how strongly a dead one shows (1 a blade, less for a card, which stands for many)
fn grass_albedo(p: vec2f, bseed: u32, t: f32, sea: vec4f, cured: f32) -> vec3f {
    let var1 = vnoise_d(p * 0.02, 21u).x * 0.5 + 0.5;
    let var2 = vnoise_d(p * 0.11, 22u).x * 0.5 + 0.5;
    var base = mix(vec3f(0.045, 0.076, 0.029), vec3f(0.088, 0.111, 0.046), var1);
    base = mix(base, vec3f(0.060, 0.099, 0.034), rand_u(bseed + 9u) * 0.6);
    // no two blades alike: yellower or bluer, brighter or duller
    base = mix(base, mix(vec3f(0.092, 0.108, 0.036), vec3f(0.038, 0.076, 0.041), rand_u(bseed + 12u)), 0.35) * (0.78 + 0.44 * rand_u(bseed + 11u));
    let dry = smoothstep(0.76, 0.93, rand_u(bseed + 10u) + (var2 - 0.5) * 0.35);
    base = mix(base, vec3f(0.215, 0.180, 0.105), dry * cured);
    // seasons: fresh in spring, drying through autumn, mostly straw in winter (nothing in summer)
    if (sea.y + sea.z > 0.0) { base = season_grass(base, clamp(rand_u(bseed + 13u) * 0.75 + var2 * 0.25, 0.0, 1.0), sea); }
    let tip = mix(base * 1.25 + vec3f(0.02, 0.02, 0.0), vec3f(0.20, 0.18, 0.09), 0.25 * smoothstep(0.7, 1.0, t));
    return mix(base * 0.78, tip, smoothstep(0.0, 0.85, t));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    var s = surface_default();
    var alb = i.color * (1.0 - 0.12 * i.side * i.side);       // faint midrib/edge shading
    var tt = i.t;
    if (i.form < 0.0) {
        // a seed head: spikelets either side of the stem, in a tight spike or a looser one
        let k = i.t * 24.0 + select(0.0, 0.5, i.side > 0.0);
        let fine = 1.0 - smoothstep(0.25, 0.6, fwidth(i.t) * 24.0);
        let x = abs(i.side);
        let shape = (0.35 + 0.65 * smoothstep(0.0, 0.25, i.t)) * (1.0 - i.t * i.t * i.t);
        let loose = f32(i.card & 3u) / 3.0;
        if (fine > 0.3) {
            // grains like small pointed eggs, each leaning out from the stem and lapping over the next one up
            var hit = x < 0.07;
            var tone = 0.7;
            for (var j = 0; j < 3; j++) {
                let n = floor(k) - f32(j);
                let r = rand_u(i.card + u32(max(n, 0.0)) * 2246822519u + select(0u, 77u, i.side > 0.0));
                let c = vec2f(shape * mix(0.34, 0.56, loose * r), n + 0.95 + 0.3 * r);
                let d = vec2f(x, k) - c;
                if (r < 0.42 * loose) { continue; } // (a panicle has gaps between its spikelets)
                let out = mix(0.22, 0.42, r);
                let al = (d.y + d.x * out) / 1.05;
                let ac = (d.x - d.y * out) / (shape * mix(0.42, 0.30, loose));
                if (al * al + ac * ac * (1.25 + 0.75 * al) < 1.0) {
                    hit = true;
                    tone = (0.66 + 0.46 * r) * (1.0 - 0.45 * ac * ac) * (0.84 + 0.30 * al) * (1.0 - 0.22 * i.side);
                    break;
                }
            }
            if (!hit) { discard; }
            alb *= mix(0.9, tone, fine);
        } else if (x > shape * mix(0.8, 0.5, loose)) { discard; }
        tt = 1.0;
    } else if (i.form >= LEAF_FORM) {
        // a broad leaf: a pale midrib, side veins with the blade bulging between them, a wavy edge, holes of slugs
        let r = i.form - LEAF_FORM;
        let x = abs(i.side);
        let edge = 0.88 + 0.08 * sin(i.t * 31.0 + r * 40.0 + select(0.0, 2.0, i.side > 0.0)) + 0.04 * sin(i.t * 77.0 + r * 90.0);
        if (x > edge) { discard; }
        let fine = 1.0 - smoothstep(0.15, 0.5, fwidth(i.t) * 11.0);
        let v = fract(i.t * 11.0 - x * 2.2 + r * 5.0);
        let vein = (1.0 - smoothstep(0.0, 0.10, min(v, 1.0 - v))) * (1.0 - x * 0.7) * fine;
        let rib = 1.0 - smoothstep(0.03, 0.09, x + i.t * 0.03);
        let bulge = sin(v * 3.1416);
        alb *= mix(1.0, 0.72 + 0.42 * bulge, fine) * (0.80 + 0.25 * i.t);
        alb = mix(alb, i.color * vec3f(1.75, 1.55, 1.70), max(rib * 0.75, vein * 0.35));
        // older leaves yellow from the rim
        alb = mix(alb, vec3f(0.17, 0.14, 0.045), smoothstep(0.72, 1.0, r) * smoothstep(0.45, 1.0, x * 0.6 + i.t * 0.5));
    } else if (i.card == 0u && i.form > 0.0) {
        // a blade of grass: a pale keel down its middle, fine ribs beside it, folded so that one half is a shade darker,
        // the tip withered on some, a brown fleck here and there
        let fine = 1.0 - smoothstep(0.10, 0.35, fwidth(i.side));
        if (fine > 0.0) {
            let x = abs(i.side);
            let ribs = 0.5 + 0.5 * cos(x * 19.0);
            var c = i.color * (0.90 + 0.16 * ribs) * (1.0 + 0.10 * sign(i.side));
            c = mix(c, i.color * vec3f(1.45, 1.35, 1.35), 1.0 - smoothstep(0.05, 0.14, x));
            let along = i.t + 0.06 * sin(i.side * 7.0 + i.form * 50.0);
            let wither = 1.0 - 0.55 * smoothstep(0.45, 1.0, i.form);
            c = mix(c, vec3f(0.19, 0.145, 0.075) * (0.8 + 0.3 * ribs), smoothstep(wither, wither + 0.12, along) * step(0.35, i.form));
            let fleck = vnoise_d(vec2f(i.side * 1.6 + i.form * 311.0, i.t * 26.0), 41u).x;
            c = mix(c, vec3f(0.10, 0.070, 0.035), smoothstep(0.62, 0.80, fleck) * 0.7);
            alb = mix(alb, c, fine);
        }
    } else if (i.card != 0u) {
        // two overlapping rows of fine blades cut out of the card; each has its own height, lean and tone
        let x = (i.side * 0.5 + 0.5) * i.form;
        var hit = false;
        // (close by they are three rows of narrow blades: two of broad ones are a comb of spikes)
        let broad = select(smoothstep(0.03, 0.16, fwidth(x)), 1.0, i.form >= FAR_TEETH);
        // (a small tuft's blades are finer: grass is one to three millimetres wide)
        let slim = select(1.0, 0.55, i.form < CARD_TEETH - 0.5);
        for (var r = 0u; r < select(select(3u, 5u, slim < 1.0), 2u, broad > 0.9); r++) {
            let xr = x + f32(r) * select(select(0.37, 0.23, slim < 1.0), 0.5, broad > 0.9);
            let cell = floor(xr);
            let ts = i.card + u32(cell) * 2246822519u + r * 3266489917u;
            let hg = 0.22 + 0.78 * rand_u(ts);
            let u = i.t / hg;
            let c = 0.5 + (rand_u(ts + 1u) - 0.5) * 0.4 + (rand_u(ts + 2u) - 0.5) * 1.6 * u * u;
            if (u < 1.0 && abs(xr - cell - c) < select(mix(0.13 * slim, 0.26, broad), 0.40, i.form >= FAR_TEETH) * (1.0 - mix(u * u, u, broad) * 0.85)) {
                hit = true;
                tt = u;
                alb = i.color * (0.65 + 0.7 * rand_u(ts + 3u));
                // dead straw and thatch among the green
                alb = mix(alb, vec3f(0.15, 0.135, 0.07) * (0.45 + 0.6 * rand_u(ts + 5u)), step(select(0.80, 0.93, i.form == MOWN_TEETH), rand_u(ts + 4u)));
                alb *= mix(0.50, 1.15, u);
                break;
            }
        }
        if (!hit) { discard; }
    }
    s.albedo = alb;
    s.n = normalize(i.normal);
    // matt: a sward looked at towards a low sun must not glare white
    s.rough = 0.74;
    s.f0 = 0.025;
    s.wrap = 0.5;
    s.ao = 0.42 + 0.58 * smoothstep(0.0, 0.8, tt);            // roots sit in the thatch
    // (a living blade hands on as much of the sun as it throws back, and yellower: against a low sun a green meadow glows, and the
    // dry straws in it are only a little brighter. Straw is a pithy tube: it lets less through than its pale colour says)
    let low_sun = 1.0 - smoothstep(0.18, 0.55, G.sun_dir.y);
    // (by its paleness, not its hue: in dry country living grass is olive)
    let living = 1.0 - smoothstep(0.085, 0.150, dot(alb, vec3f(0.3, 0.6, 0.1)));
    let through = mix(0.52, mix(0.34, 1.25, living), low_sun);
    if (G.sun_dir.y < 0.7) { s.sun_occ = exp(-0.60 * i.deep); }
    s.trans = alb * vec3f(1.0, 1.02, 0.50) * through * tt * select(1.0, 0.5, i.card != 0u && i.form > 0.0);
    // (fallen snow bends blades and slides off them: the tips stand out of it)
    g_snow_hold = 1.0 - 0.64 * smoothstep(0.0, 0.45, tt);
    var col = lit(s, i.rel, i.clip.xy);
    return vec4f(apply_fog(col, i.rel), 1.0);
}
