// RT_NO_REFLECTIONS: bark, rocks, animals and grass keep the sky in their reflection (lighting.wgsl RT_REFLECT)
// Procedural grass: no buffers at all. Each instance is a tuft of blades on a
// camera-snapped grid; position, height and density come from world functions.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;

const SPACING: f32 = 0.42;
const BLADES: u32 = 7u;
const VERTS_PER_BLADE: u32 = 15u; // 3 segments: two quads and a tip triangle (7 x 15 = the 105 vertices the renderer draws)
// Under-layer: short cards, each cut into a row of fine blades in the fragment shader (thatch,
// dead straw, the mat that hides the ground between the tall blades). Near the camera only.
const CARDS: u32 = 9u;
const CARD_TEETH: f32 = 8.0;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) t: f32,
    @location(4) side: f32,
    @location(5) @interpolate(flat) card: u32,   // 0 = a tall blade, otherwise the card's seed
};

struct Tuft { a: vec4f, b: vec4f }; // a: x, h, z, amount (<0 = none); b: normal.x, the place's season (tuft_season), normal.z, unused
// The ground normal of a tuft (its y comes back from x and z: the ground near the camera faces up).
fn tuft_normal(t: Tuft) -> vec3f { return vec3f(t.b.x, sqrt(max(1.0 - t.b.x * t.b.x - t.b.z * t.b.z, 0.0)), t.b.z); }
// The season of the tuft's own place (season_set at the prep pass, packed 9/5/5/5 bits): its grass dries, freshens
// and stands as tall as the trees round it have their season, not the camera's.
fn tuft_season(t: Tuft) -> vec4f {
    let u = u32(t.b.y);
    return vec4f(f32(u & 511u) / 127.75, f32((u >> 9u) & 31u) / 31.0, f32((u >> 14u) & 31u) / 31.0, 0.5 + f32((u >> 19u) & 31u) / 62.0);
}
@group(2) @binding(0) var<storage, read> tufts: array<Tuft>;
@group(3) @binding(0) var<storage, read_write> tufts_w: array<Tuft>;

// The buffer wraps round: a lattice cell keeps its slot for as long as the grid covers it, so when the camera
// moves only the cells that enter the grid are worked out.
fn grass_side() -> i32 { return i32(min(u32(2.0 * G.misc.y / SPACING), 600u)); }
// The lowest cell of the grid, on the cube face.
fn grass_low(n: i32) -> vec2i { return PL.grass_cell.xy + vec2i(i32(PL.grass.morph_start), i32(PL.grass.morph_end)) - vec2i(n / 2); }
// The cell on the cube face that slot `ii` holds.
fn tuft_cell(ii: u32) -> vec2i {
    let n = grass_side();
    let low = grass_low(n);
    return low + ((vec2i(i32(ii) % n, i32(ii) / n) - low) % n + n) % n;
}
// How much of its grass a cell this far from the camera keeps, and whether its tuft is one of those kept.
fn tuft_keep(dist: f32) -> f32 { return 1.0 - smoothstep(G.misc.y * 0.35, G.misc.y, dist); }
fn tuft_kept(cell: vec2i, keep: f32) -> bool {
    return f32((hash3(vec3i(cell, PL.grass_cell.w), 0x6a55u) >> 7u) & 0xffu) / 255.0 <= keep;
}

// Per-frame prep: one thread per grid cell, does all the expensive world queries once. PL.grass_cell.z says which
// cells are due (renderer.rs grass_due): all of them (0), or those the camera's last step brought in and every eighth row.
@compute @workgroup_size(64)
fn prep(@builtin(global_invocation_id) gid: vec3u) {
    let radius = G.misc.y;
    let n_side = grass_side();
    let ii = gid.x + gid.y * 65535u * 64u;
    if (ii >= u32(n_side * n_side)) { return; }
    let ci = tuft_cell(ii);
    let due = PL.grass_cell.z;
    if (due != 0) {
        let old = grass_low(n_side) - vec2i((due & 0xffff) - 32768, ((due >> 16u) & 0xfff) - 2048);
        let held = all(ci >= old) && all(ci < old + vec2i(n_side));
        if (held && ((i32(ii) / n_side) & 7) != ((due >> 28u) & 7)) { return; }
    }
    var out: Tuft;
    out.a = vec4f(0.0, 0.0, 0.0, -1.0);
    out.b = vec4f(0.0, 1.0, 0.0, 0.0);
    // The grass lattice lives on the camera's cube face (see Planets.grass),
    // so tufts stay put on the planet as the camera moves.
    if ((body_flags(0u) & 2u) == 0u) { tufts_w[ii] = out; return; }
    let node = PL.grass;
    g_mtn_off = (node.info & 0x2000u) != 0u;
    // offset from the lattice origin cell (the origin is snapped so it rarely moves; the
    // camera's offset from it rides in the node's two morph fields)
    let go = ci - PL.grass_cell.xy;
    let h0 = hash3(vec3i(ci, PL.grass_cell.w), 0x6a55u);
    let jitter = vec2f(f32(h0 & 0xffffu), f32(h0 >> 16u)) / 65535.0;
    let sp = sphere_point(node.uv0, node.info & 7u, (vec2f(go) + jitter) * node.half);
    let off = sp.off * PL.bodies[0].center.w;
    let wp = wpos_add(WPos(node.pos_i, node.pos_f), off);
    let rot = body_rot(0u);
    let flat = node.center_rel + rot * off;
    let dist = length(flat.xz);
    // (the vertex shader leaves out the tufts that are too far this frame; here with room to spare, for the camera
    // comes nearer before the cell is worked out again)
    if (dist > radius + 4.0 || !tuft_kept(ci, tuft_keep(dist) + 0.3)) { tufts_w[ii] = out; return; }
    // (the four heights for the slope, 0.6 m away, use this spot's shape multipliers: finding them is the dear part)
    let hq = terrain_height_hq(0u, wp, sp.dir);
    let h = hq.h;
    let t1 = tangent_x(sp.dir);
    let t2 = cross(sp.dir, t1);
    let nb = normalize(sp.dir * 1.2
        + t1 * (terrain_height_q(0u, wpos_add(wp, -t1 * 0.6), sp.dir, hq.q) - terrain_height_q(0u, wpos_add(wp, t1 * 0.6), sp.dir, hq.q))
        + t2 * (terrain_height_q(0u, wpos_add(wp, -t2 * 0.6), sp.dir, hq.q) - terrain_height_q(0u, wpos_add(wp, t2 * 0.6), sp.dir, hq.q)));
    let slope = 1.0 - dot(nb, sp.dir);
    // the biome of this spot: how much grass there is, its colour and its height
    // (biome_here, with the climate kept for the season)
    var gcl = vec4f(0.0);
    var bs: BiomeSample;
    if (biome_mode(0u)) {
        gcl = climate_at(0u, wp, sp.dir, h);
        g_delta = delta_ground(0u, h);
        bs = biome_sample(0u, gcl, max(h - zero_level(0u), 0.0), slope);
    } else {
        bs = biome_here(0u, wp, sp.dir, h, slope);
    }
    let dens_forest = forest_density_f(0u, wp, sp.dir, h, slope, bs.d.x);
    // under trees grass keeps to the light gaps, in clumps, instead of a thin even sprinkle
    let glade = smoothstep(0.56, 0.78, fbm3(wp, 3, 4u, 2u, 6u) * 0.5 + 0.5);
    var amount = mix(1.0, glade * 0.6, smoothstep(0.22, 0.62, dens_forest)) * (1.0 - smoothstep(0.13, 0.23, slope)) * vegetation_mask(0u, wp);
    let tl = PL.bodies[0].biome0.zw;
    // (g_wl: the sea, or the river that runs here)
    amount *= smoothstep(g_wl + 1.0, g_wl + 2.5, h) * (1.0 - smoothstep(tl.x + 50.0, tl.y, climate_height(0u, h, sp.dir)));
    amount *= 0.6 + 0.5 * (fbm3(wp, 3, 6u, 2u, 5u) * 0.5 + 0.5);
    let bio = bs.a.w >= 0.0;
    if (bio) {
        // bare ground comes in patches (the same field terrain.wgsl bares the turf with), snow and rock carry none
        let pn = fbm3(wp, 3, 6u, 2u, 23u) * 0.275 + fbm3(wp, 5, 5u, 2u, 22u) * 0.225 + 0.5;
        let tb = bs.a.w * 1.4 - 0.2;
        amount *= (1.0 - smoothstep(tb - 0.2, tb + 0.2, pn)) * (1.0 - smoothstep(0.3, 0.7, bs.d.z)) * (1.0 - smoothstep(0.4, 0.8, bs.e.y));
        // open water of the pools carries no grass (reeds stand in the shallow rim), and where heather
        // or sage covers the ground the grass is thin (the same fields terrain.wgsl paints them with)
        if (bs.e.z > 0.0) { amount *= 1.0 - smoothstep(0.83 - 0.5 * bs.e.z, 0.88 - 0.5 * bs.e.z, pn) * (1.0 - smoothstep(0.02, 0.07, slope)); }
        if (bs.f.w > 0.0) {
            let st = 0.5 + (0.5 - bs.f.w) * 0.6;
            amount *= 1.0 - 0.75 * smoothstep(st - 0.05, st + 0.05, (fbm3(wp, 5, 8u, 2u, 21u) * 0.5 + 0.5) * 0.55 + (fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5) * 0.25 + 0.1);
        }
    }
    // in the open every cell carries a tuft (thin places get shorter grass, not bare cells)
    if (rand_u(h0) > amount * mix(1.7, 1.0, smoothstep(0.22, 0.62, dens_forest))) { tufts_w[ii] = out; return; }
    // stored in the camera's tangent frame (x, height, z), like G.cam_pos
    var packed = amount;
    if (bio) {
        // amount, tint and height share the one free float (quantised with a random offset, so no steps show)
        let dz = vec4f(rand_u(h0 + 21u), rand_u(h0 + 22u), rand_u(h0 + 23u), rand_u(h0 + 24u));
        let qc = vec3u(clamp(bs.a.rgb * (31.0 / 1.5) + dz.xyz, vec3f(0.0), vec3f(31.0)));
        let qh = u32(clamp((bs.c.w - 0.3) * (3.0 / 1.4) + dz.w, 0.0, 3.0));
        packed = f32(u32(clamp(amount, 0.0, 1.98) * 64.0) | (qc.x << 7u) | (qc.y << 12u) | (qc.z << 17u) | (qh << 22u));
    }
    out.a = vec4f(flat + rot * (sp.dir * h) + G.cam_pos.xyz, packed);
    // the season of this place, as terrain.wgsl works it out for the ground under it and veg.wgsl for the plants
    season_set(sp.dir.y, place_temp(biome_mode(0u), gcl.x, sp.dir.y));
    if (biome_mode(0u)) {
        let tdry = g_sea_dry * tropical_dry_share(gcl.y);
        g_sea.z = max(g_sea.z, 0.85 * tdry);
        g_sea.w = min(g_sea.w, 1.0 - 0.25 * tdry);
    }
    let qs = vec4u(clamp(g_sea * vec4f(127.75, 31.0, 31.0, 62.0) - vec4f(0.0, 0.0, 0.0, 31.0) + 0.5, vec4f(0.0), vec4f(511.0, 31.0, 31.0, 31.0)));
    let nr = rot * nb;
    out.b = vec4f(nr.x, f32(qs.x | (qs.y << 9u) | (qs.z << 14u) | (qs.w << 19u)), nr.z, 0.0);
    tufts_w[ii] = out;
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

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ii: u32) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0); // culled by default
    let tuft = tufts[ii];
    let tb = tuft_unpack(tuft.a.w);
    let amount = tb.amount;
    if (amount < 0.0) { return o; }
    let p = tuft.a.xz;
    let h = tuft.a.y;
    let n = tuft_normal(tuft);
    let sea = tuft_season(tuft);
    let relc = vec3f(p.x, h + 0.3, p.y) - G.cam_pos.xyz;
    for (var i = 0u; i < 6u; i++) {
        let pl = G.frustum[i];
        if (dot(pl.xyz, relc) + pl.w < -1.0) { return o; }
    }
    let cell = tuft_cell(ii);
    let dist = length(relc.xz);
    let keep = tuft_keep(dist);
    if (dist > G.misc.y || !tuft_kept(cell, keep + 0.15)) { return o; }
    let h0 = tuft_seed(cell);
    o.card = 0u;
    let blade = vid / VERTS_PER_BLADE;
    let k = vid % VERTS_PER_BLADE;
    // fewer, wider blades with distance
    let active_blades = u32(mix(2.0, f32(BLADES) + 0.5, smoothstep(0.25, 0.8, keep)));
    if (blade >= active_blades) { return o; }
    let bseed = h0 + blade * 7919u;
    let ang = rand_u(bseed) * 6.283;
    let dir = vec2f(cos(ang), sin(ang));
    let perp = vec2f(-dir.y, dir.x);
    // blades of one tuft share a root and splay outwards: reads as a clump
    let root = p + dir * (0.02 + 0.20 * rand_u(bseed + 1u)); // spread over the cell: a sward, with the clumping left to height and colour
    let patch_n = vnoise_d(p * 0.35, 33u).x * 0.5 + 0.5;
    let height = (0.16 + 0.50 * rand_u(bseed + 2u)) * mix(0.45, 1.0, keep) * (0.45 + 0.75 * amount) * (0.6 + 0.8 * patch_n) * tb.tall * PL.bodies[0u].tint_a.w * sea.w; // (tint_a.w: the body's flora grass_height dial, 1 by default)
    let lean = 0.15 + 0.75 * rand_u(bseed + 3u);
    let width = (0.005 + 0.008 * rand_u(bseed + 4u)) * (1.0 + (1.0 - keep) * 2.5);
    // strip layout: three quads then the tip
    var seg_t = array<f32, 4>(0.0, 0.42, 0.80, 1.0);
    var t = 1.0;
    var s = 0.0;
    if (k < 12u) {
        let q = k / 6u;
        let c = k % 6u;
        let upper = c == 2u || c == 3u || c == 5u;
        t = seg_t[q + select(0u, 1u, upper)];
        s = select(-1.0, 1.0, c == 1u || c == 4u || c == 5u);
    } else if (k < 14u) {
        t = seg_t[2];
        s = select(-1.0, 1.0, k == 13u);
    }
    let w = width * (1.0 - t * 0.8);
    // bend: own curvature plus gusty wind
    let time = G.cam_pos.w;
    let gust = wind_gust(p, time);
    let wind = ((sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.5 + sin(time * 3.1 + p.x * 0.9 + f32(blade)) * 0.2) * (0.35 + 0.65 * gust) + 0.1 + 1.0 * gust) * G.fog.w;
    let bend = dir * lean * t * t + vec2f(1.0, 0.35) * wind * 0.22 * t * t;
    let off = perp * s * w + bend * height;
    let rise = height * (t - 0.32 * lean * t * t);
    let wp = vec3f(root.x + off.x, h + rise, root.y + off.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(dir.x, 0.0, dir.y) * (0.25 + lean * t) + vec3f(perp.x, 0.0, perp.y) * s * 0.45);
    // blades pressed over by a gust turn their paler, shinier face to the sky: the silver wave that crosses a meadow
    o.color = grass_tinted(grass_albedo(p, bseed, t, sea), tb.tint) * (1.0 + 0.22 * gust * t * min(G.fog.w, 1.5));
    o.t = t;
    o.side = s;
    return o;
}

// The under-layer is drawn for the square of cells around the camera only (see the renderer).
@vertex
fn vs_card(@builtin(vertex_index) vid: u32, @builtin(instance_index) ci: u32) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0); // culled by default
    o.card = 1u;
    let n_side = min(u32(2.0 * G.misc.y / SPACING), 600u);
    let n_near = min((n_side * 38u / 200u) * 2u + 2u, n_side);
    let m = (n_side - n_near) / 2u;
    let low = grass_low(i32(n_side));
    let cell = low + vec2i(i32(ci % n_near + m), i32(ci / n_near + m));
    let slot = (cell % i32(n_side) + i32(n_side)) % i32(n_side);
    let ii = u32(slot.x + slot.y * i32(n_side));
    let tuft = tufts[ii];
    let tb = tuft_unpack(tuft.a.w);
    let amount = tb.amount;
    if (amount < 0.0) { return o; }
    let p = tuft.a.xz;
    let h = tuft.a.y;
    let n = tuft_normal(tuft);
    let sea = tuft_season(tuft);
    let relc = vec3f(p.x, h + 0.1, p.y) - G.cam_pos.xyz;
    for (var i = 0u; i < 6u; i++) {
        let pl = G.frustum[i];
        if (dot(pl.xyz, relc) + pl.w < -0.5) { return o; }
    }
    let h0 = tuft_seed(cell);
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
    let ch = (0.05 + 0.12 * rand_u(cseed + 3u) * rand_u(cseed + 6u)) * (0.55 + 0.6 * amount) * (0.7 + 0.6 * patch_n) * mix(0.35, 1.0, fade) * mix(1.0, tb.tall, 0.6) * mix(1.0, sea.w, 0.6);
    let time = G.cam_pos.w;
    let wind = (sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.3 + 0.1 + 1.0 * wind_gust(p, time)) * G.fog.w;
    let top = dir * (0.5 * rand_u(cseed + 4u) - 0.1) * ch + vec2f(1.0, 0.35) * wind * 0.03;
    let q = d + perp * s * 0.085 + top * t;
    // the root follows the slope of the ground under the tuft
    let wp = vec3f(p.x + q.x, h - (n.x * (d.x + perp.x * s * 0.085) + n.z * (d.y + perp.y * s * 0.085)) / max(n.y, 0.3) - 0.01 + ch * t, p.y + q.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(dir.x, 0.0, dir.y) * 0.35);
    // (the cards are the sward from a few metres out: the gust's sheen must carry over them as a broad wave, or it
    // stops where the blades end; terrain.wgsl gust_far carries it on beyond them)
    let gk = wind_gust(p, time) * min(G.fog.w, 1.5) * (0.12 * t + 0.30 * (0.4 + 0.6 * t) * smoothstep(8.0, 35.0, length(relc)));
    o.color = grass_tinted(grass_albedo(p, cseed, 0.45, sea), tb.tint) * (1.0 + gk * vec3f(1.0, 0.96, 0.72));
    o.t = t;
    o.side = s;
    o.card = cseed | 1u;
    return o;
}

// ------------------------------------------------------------------ material
// Blade colour: meadow-scale drift, per-blade variation, dry straw, pale tips.
// The biome's tint on a blade. In straw-coloured biomes most blades are cured: dead straw, not
// green blades seen through yellow glass.
fn grass_tinted(c: vec3f, tint: vec3f) -> vec3f {
    let dry = smoothstep(1.02, 1.30, tint.r / max(tint.g, 0.01));
    return mix(c * tint, vec3f(0.21, 0.18, 0.09) * (0.7 + 2.5 * c.g) * mix(vec3f(1.0), tint, 0.3), dry * 0.8);
}

fn grass_albedo(p: vec2f, bseed: u32, t: f32, sea: vec4f) -> vec3f {
    let var1 = vnoise_d(p * 0.02, 21u).x * 0.5 + 0.5;
    let var2 = vnoise_d(p * 0.11, 22u).x * 0.5 + 0.5;
    var base = mix(vec3f(0.036, 0.082, 0.024), vec3f(0.075, 0.120, 0.036), var1);
    base = mix(base, vec3f(0.058, 0.108, 0.030), rand_u(bseed + 9u) * 0.6);
    // no two blades alike: yellower or bluer, brighter or duller
    base = mix(base, mix(vec3f(0.090, 0.115, 0.028), vec3f(0.034, 0.082, 0.040), rand_u(bseed + 12u)), 0.35) * (0.78 + 0.44 * rand_u(bseed + 11u));
    let dry = smoothstep(0.80, 0.95, rand_u(bseed + 10u) + (var2 - 0.5) * 0.35);
    base = mix(base, vec3f(0.22, 0.19, 0.095), dry);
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
    if (i.card != 0u) {
        // two overlapping rows of fine blades cut out of the card; each has its own height, lean and tone
        let x = (i.side * 0.5 + 0.5) * CARD_TEETH;
        var hit = false;
        for (var r = 0u; r < 2u; r++) {
            let xr = x + f32(r) * 0.5;
            let cell = floor(xr);
            let ts = i.card + u32(cell) * 2246822519u + r * 3266489917u;
            let hg = 0.22 + 0.78 * rand_u(ts);
            let u = i.t / hg;
            let c = 0.5 + (rand_u(ts + 1u) - 0.5) * 0.4 + (rand_u(ts + 2u) - 0.5) * 1.6 * u * u;
            if (u < 1.0 && abs(xr - cell - c) < 0.26 * (1.0 - u * 0.85)) {
                hit = true;
                tt = u;
                alb = i.color * (0.65 + 0.7 * rand_u(ts + 3u));
                // dead straw and thatch among the green
                alb = mix(alb, vec3f(0.15, 0.135, 0.07) * (0.45 + 0.6 * rand_u(ts + 5u)), step(0.80, rand_u(ts + 4u)));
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
    s.ao = 0.55 + 0.45 * smoothstep(0.0, 0.7, tt);            // roots sit in the thatch
    s.trans = alb * vec3f(0.9, 1.1, 0.4) * 0.7 * tt * select(1.0, 0.5, i.card != 0u);
    var col = lit(s, i.rel, i.clip.xy);
    return vec4f(apply_fog(col, i.rel), 1.0);
}
