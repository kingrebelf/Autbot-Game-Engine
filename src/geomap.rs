//! A simulated planet's map (geology.rs) as the terrain reads it.
//!
//! `get` makes the map of a planet, or finds the one made before: in memory, or on disk (`cache/planets/` beside the
//! executable, one 16-bit PNG a planet). `PlanetMap::at` reads it at a place: the land through a smooth surface
//! (a quadratic B-spline over nine cells), and the rivers and lakes as shapes of their own, so a river a few metres wide
//! runs through a map whose cells are half a kilometre.
//!
//! The terrain recipe uses it through the layer kinds `earth`, `earth_relief` and `earth_coast` (the same as the Earth map's,
//! see earth.rs) and two of its own: `geo_river` (op river: carves the rivers and lakes and says where their water
//! stands) and `geo_open` (a mask: 0 on the floor of a valley and in a lake, 1 away from them, so mountains and hills
//! leave the rivers' ways open). The shaders hold a twin of `at` (`geo_at` in shaders/planet.wgsl): keep the numbers the same.

use crate::geology::{self, GeoMap, GeoRules, Overview, H, NB, OFFSET, W};
use crate::procgen::{mix, smoothstep, vnoise3, WPos};
use glam::{IVec2, IVec3, Vec2, Vec3};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// a map made by another version of the simulation is made again
const VERSION: u32 = 3;
/// cells of the map to a block of the overview the terrain nodes are judged by
const BLOCK: usize = 8;
const BW: usize = W / BLOCK;
const BH: usize = H / BLOCK;
/// seed of the noises that bend the map's rivers and coasts
pub const BEND_SEED: u32 = 0x6e0b;
const NICK_SEED: u32 = 0x6e0c;
/// how far a brook drops from one pool to the next, in metres (`STEP` in planet.wgsl's geo_at)
const STEP: f32 = 0.45;
/// how far from its line a river's valley may reach, in cells
pub const REACH: f32 = 0.75;

#[derive(Clone, Copy, Default)]
struct Block {
    /// widest river, metres
    width: f32,
    lake: bool,
    relief: f32,
}

pub struct PlanetMap {
    /// tells maps apart (the renderer keeps one on the GPU)
    pub id: u64,
    pub seed: u32,
    pub radius: f32,
    pub rules: GeoRules,
    pub land: Vec<[u16; 4]>,
    pub water: Vec<[u16; 4]>,
    pub overview: Overview,
    blocks: Vec<Block>,
}

/// What the map says about a place.
#[derive(Clone, Copy, Debug, Default)]
pub struct GeoAt {
    /// height above the sea (m), temperature, moisture, relief: as `earth::sample`
    pub e: [f32; 4],
    /// the slope of that height, metres a metre along the ground (body space)
    pub g: Vec3,
    /// 0 on a valley's floor and in a lake, 1 away from them
    pub open: f32,
    /// metres to the nearest river's line (MAX: none near), how far its valley may reach, half its width
    pub d: f32,
    pub reach: f32,
    pub hw: f32,
    /// and the half width its valley is made for
    pub vw: f32,
    /// the river's level above the sea, how much it falls (metres a metre) and which way it runs
    pub lv: f32,
    pub fall: f32,
    /// 0 where its banks are steep, 1 where they are flat
    pub bank: f32,
    /// how much of a brook's run from one pool down to the next is here, 0..1
    pub rapid: f32,
    /// how far the crest of a brook's bank stands back (above 0) or juts out here, and how much of the bank has slumped
    pub nick: f32,
    pub slump: f32,
    pub flow: Vec3,
    /// how much of a lake is here, 0..1, and its level above the sea
    pub lake: f32,
    pub lake_lv: f32,
}

/// An angle from its tangent `t` (0..1), in cells (512 = 45 degrees). One polynomial on both sides instead of the
/// GPU's own atan, whose error of a few metres would put the rivers in two places.
fn angle(t: f32) -> f32 {
    let s = t * t;
    (512.0 / 0.785_409_6) * t * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1))))
}

fn octant(a: f32, b: f32) -> (i32, f32) {
    // (the angle whose tangent is a / b, a and b not negative: whole cells and the rest, so the rest stays exact)
    if a <= b { (0, angle(a / b.max(1.0e-20))) } else { (1024, -angle(b / a.max(1.0e-20))) }
}

/// The cell under a direction, and the place in it (0..1, 0..1).
pub fn cell_of(up: Vec3) -> (IVec2, Vec2) {
    let r = (up.x * up.x + up.z * up.z).sqrt();
    let (mut b, mut o) = octant(up.z.abs(), up.x.abs());
    if up.x < 0.0 {
        b = 2048 - b;
        o = -o;
    }
    if up.z > 0.0 {
        b = -b;
        o = -o;
    }
    let (mut c, mut q) = octant(up.y.abs(), r);
    if up.y > 0.0 {
        c = -c;
        q = -q;
    }
    let f = Vec2::new(o.floor(), q.floor());
    (IVec2::new(2048 + b + f.x as i32, 1024 + c + f.y as i32), Vec2::new(o - f.x, q - f.y))
}

/// The same for a place in the world, to a fraction of a millimetre: 32 bit angles alone know it to some 3 cm, and two
/// pieces of ground that meet at a brook each drew its bank at their own. The angles are those of an anchor near by, the
/// same for all who ask, and the way from it is added. Twin of the first lines of `geo_at` in planet.wgsl.
pub fn cell_at(p: WPos) -> (IVec2, Vec2) {
    let a: IVec3 = ((p.i + 32) >> 6) << 6;
    let af = a.as_vec3();
    let d = (p.i - a).as_vec3() + p.f;
    let (c, mut f) = cell_of(af.normalize());
    let ro = (af.x * af.x + af.z * af.z).sqrt().max(1.0);
    let x = (d.x * af.z - d.z * af.x) / ro;
    let o = (d.x * af.x + d.z * af.z) / ro;
    let o = o + x * x / (2.0 * ro);
    let cells = 2048.0 / std::f32::consts::PI;
    f.x += cells * (x / (ro + o));
    f.y -= cells * ((d.y * ro - o * af.y) / (af.y * af.y + ro * ro + d.y * af.y + o * ro));
    let fl = f.floor();
    (c + fl.as_ivec2(), f - fl)
}

fn weights(f: f32) -> [f32; 3] {
    let t = f - 0.5;
    [0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t)]
}

impl std::fmt::Debug for PlanetMap {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "PlanetMap({:016x}, seed {})", self.id, self.seed)
    }
}

impl PlanetMap {
    pub fn new(id: u64, seed: u32, radius: f32, rules: GeoRules, m: GeoMap) -> PlanetMap {
        let mut blocks = vec![Block::default(); BW * BH];
        for y in 0..H {
            for x in 0..W {
                let i = y * W + x;
                let b = &mut blocks[y / BLOCK * BW + x / BLOCK];
                b.width = b.width.max(m.water[i][2] as f32 * geology::WIDTH_STEP);
                b.lake |= m.water[i][3] > 0;
                b.relief = b.relief.max(m.land[i][3] as f32 / 65535.0);
            }
        }
        PlanetMap { id, seed, radius, rules, land: m.land, water: m.water, overview: m.overview, blocks }
    }

    fn i(c: IVec2) -> usize {
        c.y.clamp(0, H as i32 - 1) as usize * W + c.x.rem_euclid(W as i32) as usize
    }

    /// Metres of a cell north to south.
    pub fn cell_m(&self) -> f32 {
        std::f32::consts::PI * self.radius / H as f32
    }

    /// The map at `p` (a point on the datum sphere, `up` its direction). Without `water` only the land. Twin of `geo_at` in planet.wgsl.
    pub fn at(&self, p: WPos, up: Vec3, water: bool) -> GeoAt {
        let (mut c, mut f) = cell_at(p);
        let my = std::f32::consts::PI * self.radius / 2048.0;
        let r = (up.x * up.x + up.z * up.z).sqrt().max(0.02);
        let mx = my * r;
        let east = Vec3::new(up.z, 0.0, -up.x) / r;
        let north = Vec3::new(-up.y * up.x / r, r, -up.y * up.z / r);
        // bends: the ground is stirred by three curls, 4 cells, 1 cell and a quarter of a cell across, so that nothing keeps
        // the lines of the grid
        let wn = my.log2().round() as i32;
        let unit = (wn as f32).exp2();
        let mut w = Vec2::ZERO;
        for (n, a) in [(wn + 2, 0.30f32), (wn, 0.085), (wn - 2, 0.020)] {
            // (the finest only where a river would show it)
            if n < wn && !water {
                break;
            }
            let v = vnoise3(p, 1, n.max(1) as u32, self.seed ^ BEND_SEED);
            let g = Vec3::new(v.y, v.z, v.w);
            w += Vec2::new(g.dot(north), -g.dot(east)) * (a * unit);
        }
        f += Vec2::new(w.x / mx, -w.y / my);
        let fl = f.floor();
        c += fl.as_ivec2();
        f -= fl;
        let (wx, wy) = (weights(f.x), weights(f.y));
        let mut out = GeoAt { open: 1.0, d: f32::MAX, ..Default::default() };
        // (the slopes of the three weights; the bends' own share in the slope is left out)
        let (sx, sy) = ([f.x - 1.0, 1.0 - 2.0 * f.x, f.x], [f.y - 1.0, 1.0 - 2.0 * f.y, f.y]);
        let mut g = Vec2::ZERO;
        for (j, y) in wy.iter().enumerate() {
            for (k, x) in wx.iter().enumerate() {
                let t = self.land[Self::i(c + IVec2::new(k as i32 - 1, j as i32 - 1))];
                let q = x * y;
                out.e[0] += q * (t[0] as f32 - OFFSET);
                g += Vec2::new(sx[k] * y, x * sy[j]) * (t[0] as f32 - OFFSET);
                for n in 1..4 {
                    out.e[n] += q * (t[n] as f32 / 65535.0);
                }
            }
        }
        out.g = east * (g.x / mx) - north * (g.y / my);
        if !water {
            return out;
        }
        out.reach = REACH * mx.min(my);
        let (mut lines, mut n) = ([(Vec2::ZERO, Vec2::ZERO); 9], 0);
        let mut lk = Vec2::ZERO;
        // (the rivers near: shares by closeness, so that where two meet the width and the level go over from one to the other)
        let mut s = 0.0f32;
        // (how steep it runs, going over from one line to the next: `fall` is the nearest line's alone)
        let mut slope = 0.0f32;
        let mut best = f32::MAX;
        for j in 0..3 {
            for k in 0..3 {
                let o = IVec2::new(k - 1, j - 1);
                let t = self.water[Self::i(c + o)];
                if t[3] > 0 {
                    let q = wx[k as usize] * wy[j as usize];
                    lk += Vec2::new(q, q * (t[3] - 1) as f32 * 0.125);
                }
                if t[1] & 8 == 0 {
                    continue;
                }
                let nb = NB[(t[1] & 7) as usize];
                let o2 = o + IVec2::new(nb.0, nb.1);
                let t2 = self.water[Self::i(c + o2)];
                let node = |o: IVec2, way: u16| (o.as_vec2() + Vec2::new(((way >> 4) & 63) as f32, (way >> 10) as f32) / 63.0 - f) * Vec2::new(mx, my);
                let a = node(o, t[1]);
                let ab = node(o2, t2[1]) - a;
                let l2 = ab.dot(ab).max(1.0);
                let u = (-a.dot(ab) / l2).clamp(0.0, 1.0);
                let e = a + ab * u;
                let d2 = e.dot(e);
                lines[n] = (a, ab);
                n += 1;
                let (l0, l1) = (t[0] as f32 * 0.125, t2[0] as f32 * 0.125);
                let h0 = t[2] as f32 * 0.03125;
                let h1 = if t2[1] & 8 != 0 { t2[2] as f32 * 0.03125 } else { h0 };
                let g = 1.0 / ((d2 + 625.0) * (d2 + 625.0));
                s += g;
                out.lv += g * mix(l0, l1, u);
                out.hw += g * mix(h0, h1, u);
                slope += g * (l0 - l1).max(0.0) / l2.sqrt();
                if d2 < best {
                    best = d2;
                    let l = l2.sqrt();
                    out.fall = (l0 - l1).max(0.0) / l;
                    out.flow = (east * ab.x - north * ab.y) / l;
                }
            }
        }
        if s > 0.0 {
            out.lv /= s;
            slope /= s;
            out.vw = (out.hw / s).min(0.25 * out.reach);
            out.hw = out.vw;
            out.d = best.sqrt();
            out.open = smoothstep(1.6 * out.vw + 4.0, out.reach, out.d);
            // the water alone has a last, small bend: no reach of a brook is straight, wide or steep for long. The land keeps its place.
            if out.d < (1.6 * out.vw + 4.0).max(60.0) {
                let bend = vnoise3(p, 1, (wn - 4).max(1) as u32, self.seed ^ BEND_SEED);
                let g = Vec3::new(bend.y, bend.z, bend.w);
                let aside = Vec2::new(g.dot(north), g.dot(east)) * (0.004 * unit);
                // (which side of the water this is, from -1 to 1: a smooth mean over the lines near, or two that meet would
                // leave a wall where the nearer one changes)
                let (mut near, mut side, mut sum) = (f32::MAX, 0.0f32, 0.0f32);
                for (a, ab) in &lines[..n] {
                    let a = *a - aside;
                    let l2 = ab.dot(*ab).max(1.0);
                    let e = a + *ab * (-a.dot(*ab) / l2).clamp(0.0, 1.0);
                    let d2 = e.dot(e);
                    near = near.min(d2);
                    let q = 1.0 / ((d2 + 16.0) * (d2 + 16.0));
                    sum += q;
                    side += q * (a.x * ab.y - a.y * ab.x) / (l2 * (d2 + 1.0)).sqrt();
                }
                // (nor is a brook as wide, or its bank as steep, for ten metres together: it widens into a pool, a piece of the bank
                // has slumped and lies as a low shelf, the next stands steep)
                let little = 1.0 - smoothstep(4.0, 9.0, out.vw);
                let uneven = if little > 0.0 { little * vnoise3(p, 1, 3, self.seed ^ BEND_SEED).x } else { 0.0 };
                out.hw *= (0.78 + 0.32 * bend.x) * (1.0 + 0.35 * uneven);
                // (never narrower than the ground's mesh can hold, a metre from corner to corner: where a narrow brook passed
                // between two corners the bed stood up as a dam straight across it)
                out.hw = out.hw.max(1.3);
                // (the water cuts into one bank and lays a bar of gravel on the other, now left, now right)
                out.bank = (0.5 + 0.8 * bend.y * (side / sum.max(1e-30))).clamp(0.0, 1.0);
                out.d = mix(near.sqrt(), out.d, smoothstep(20.0, 60.0, out.d));
                out.bank = (out.bank + 1.4 * uneven).clamp(0.0, 1.0);
                // (and every dozen metres a bar of gravel runs out flat into the water)
                let bar = if little > 0.0 { little * smoothstep(0.14, 0.36, vnoise3(p, 1, 3, self.seed ^ NICK_SEED).x) } else { 0.0 };
                out.bank = out.bank.max(0.85 * bar);
                // (what the ragged edge moves dies out over four metres: over less the bank was folded into a ridge with a gully behind it)
                let loose = little * (1.0 - smoothstep(out.hw, out.hw + 4.0, out.d));
                // (and stride by stride: the crest is bitten into, and where it was undercut a piece has slid down and lies as
                // a shelf half way up)
                if little > 0.0 && out.d > out.hw - 0.5 && out.d < out.hw + 8.0 {
                    let a = vnoise3(p, 1, 2, self.seed ^ NICK_SEED).x;
                    out.nick = little * (0.75 * a + 0.40 * vnoise3(p, 1, 1, self.seed ^ NICK_SEED).x);
                    out.slump = little * smoothstep(0.02, 0.22, a);
                }
                // a brook runs in steps: a pool as level as a table, then a short run over stones down to the next one. On flat
                // land the pools are long, on a hillside it is a stair. The lip of a step and the water's edge are ragged.
                // (its banks keep their even slope, or every step would stand on them as a rib)
                let small = (1.0 - smoothstep(4.0, 9.0, out.vw)) * (1.0 - smoothstep(out.hw + 0.3, out.hw + 2.0, out.d));
                let rag = if small.max(loose) > 0.0 { vnoise3(p, 1, 2, self.seed ^ BEND_SEED).x } else { 0.0 };
                if small > 0.0 {
                    // (and the run lies a little slantwise over the bed, from the gravel bar down to the cut bank: more than this and
                    // the brook falls sideways, a whole step within a stride, along the edges of the mesh)
                    let hill = smoothstep(0.04, 0.14, slope);
                    let u = out.lv / STEP + (0.4 * rag + 0.3 * (out.bank - 0.5)) * (1.0 - 0.85 * hill);
                    let run = u - u.floor();
                    // (on a steep hillside the pools are a stride long: a drop on the last quarter of each stood there as a
                    // stack of separate sheets, so there the water runs on from one to the next)
                    let lip = mix(0.72, 0.10, hill);
                    let lv = STEP * (u.floor() + 0.36 + smoothstep(lip, 1.0, run));
                    let on = small * smoothstep(1.0, 3.0, out.lv);
                    out.rapid = on * smoothstep(lip.max(0.45), lip.max(0.45) + 0.10, run) * (1.0 - smoothstep(0.94, 1.0, run));
                    out.lv = mix(out.lv, lv, on);
                }
                // (the edge is ragged, the middle always deep: or stones lay dry from bank to bank)
                out.d = (out.d + loose * (1.5 * rag + 0.8 * bar).clamp(-1.0, 1.0) * (0.6 * out.hw).min(1.2).min(out.hw - 1.05) * smoothstep(0.0, 0.8 * out.hw, out.d)).max(0.0);
            }
        }
        if lk.x > 0.0 {
            out.lake = lk.x;
            out.lake_lv = lk.y / lk.x;
            out.open *= 1.0 - smoothstep(0.0, 0.5, lk.x);
        }
        out
    }

    /// (widest river in metres, a lake, highest relief) within `arc` metres round a direction. Never less than what is there.
    pub fn around(&self, up: Vec3, arc: f32) -> (f32, bool, f32) {
        let (c, _) = cell_of(up);
        let my = self.cell_m();
        let r = (up.x * up.x + up.z * up.z).sqrt();
        // (and two cells more: the bends, the spline and a river's own reach)
        let ry = arc / my + 2.0;
        let rx = (arc / (my * (r - arc / self.radius).max(0.01)) + 2.0).min(W as f32 / 2.0 - 1.0);
        let b = |v: i32| v.div_euclid(BLOCK as i32);
        let mut out = (0.0f32, false, 0.0f32);
        for y in b(c.y - ry.ceil() as i32).max(0)..=b(c.y + ry.ceil() as i32).min(BH as i32 - 1) {
            for x in b(c.x - rx.ceil() as i32)..=b(c.x + rx.ceil() as i32) {
                let k = self.blocks[y as usize * BW + x.rem_euclid(BW as i32) as usize];
                out = (out.0.max(k.width), out.1 | k.lake, out.2.max(k.relief));
            }
        }
        out
    }

    /// The texels of the GPU texture (Rgba16Uint, W x 2H): the land, and the water under it.
    pub fn gpu_texels(&self) -> [&[u8]; 2] {
        [bytemuck::cast_slice(&self.land), bytemuck::cast_slice(&self.water)]
    }
}

/// How much room the small hills have at a height of the map: little by the sea, where a hollow would be under water and
/// a coast plain is flat. Twin of `geo_low` in planet.wgsl.
pub fn low(e: f32) -> f32 {
    mix(0.12, 1.0, smoothstep(0.0, 70.0, e.abs()))
}
/// How much wetter the ground is by a river or a lake than its rain alone makes it: woods along the rivers of dry
/// lands. Twin of `geo_damp` in planet.wgsl.
pub fn damp(g: &GeoAt, m: f32) -> f32 {
    m + (0.75 - m).max(0.0) * 0.55 * (1.0 - smoothstep(0.05, 0.45, g.open))
}

/// How the rivers and lakes cut the ground: from the height `h` (m, `sea` the sea's) to (the share cut, the height left,
/// the level of the water). `ks` scales every height (the relief knob), `kv` the depth of the cut (valley_depth). Twin of `geo_cut` in planet.wgsl.
pub fn cut(g: &GeoAt, h: f32, sea: f32, ks: f32, kv: f32) -> (f32, f32, f32) {
    let mut out = (0.0f32, h, sea);
    if g.d < g.reach {
        let lv = sea + g.lv * ks;
        // (a brook is shallow, and shallower still where it runs over stones)
        let depth = (0.2 * g.hw + mix(0.25, 0.6, smoothstep(1.0, 8.0, g.hw))).min(6.0) * (1.0 - 0.25 * g.rapid);
        // (the floor of the valley, and its sides: 24 degrees, or as wide as there is room)
        let fp = 1.6 * g.vw + 4.0;
        let wall = (30.0 + 2.2 * (h - lv - 1.0).max(0.0)).min(g.reach - fp);
        let t = kv * (1.0 - smoothstep(fp, fp + wall, g.d)) * (1.0 - g.lake) * smoothstep(-3.0, 0.5, g.e[0]);
        let bed = 1.0 - smoothstep(0.4 * g.hw, g.hw, g.d);
        // (from the water's edge up to the floor of the valley: a steep cut in one place, a flat bar in the next)
        // (steepest at the water, so that a flat bar is no puddle)
        let run = ((g.d - 0.85 * g.hw) / ((mix(g.hw + 1.9, fp, g.bank) - 0.85 * g.hw) * (1.0 + g.nick))).clamp(0.0, 1.0);
        let dry = 1.0 - run;
        let shelf = 0.46 * smoothstep(0.0, 0.34, run) + 0.54 * smoothstep(0.62, 1.0, run);
        let rise = mix(1.0 - dry * dry, shelf, g.slump * (1.0 - 0.7 * g.bank));
        out = (t, mix(h, lv + rise - depth * bed, t), sea + g.lv * ks * t);
    }
    if g.lake > 0.0 {
        let lv = g.lake_lv * ks;
        // (the shore stands above the water all round, however the small hills lie)
        let rim = out.1.max(sea + lv + 1.0 - 30.0 * g.lake);
        let w = smoothstep(0.0, 0.04, g.lake);
        out = (out.0.max(smoothstep(0.0, 0.3, g.lake)), mix(out.1, rim, w), out.2.max(sea + lv * smoothstep(0.0, 0.02, g.lake)));
    }
    out
}

// ------------------------------------------------------------------ making and keeping

static MADE: Mutex<Vec<Arc<PlanetMap>>> = Mutex::new(Vec::new());
/// one planet is made at a time (each takes every core)
static MAKING: Mutex<()> = Mutex::new(());
/// what the simulation is doing, for the loading screen
static DOING: Mutex<Option<(String, f32)>> = Mutex::new(None);

pub fn progress() -> Option<(String, f32)> {
    DOING.lock().unwrap().clone()
}

fn key(seed: u32, radius: f64, rules: &GeoRules) -> u64 {
    let s = format!("{VERSION} {seed} {radius:.3} {}", serde_json::to_string(rules).unwrap_or_default());
    xxhash_rust::xxh3::xxh3_64(s.as_bytes())
}

fn dir() -> Option<PathBuf> {
    Some(crate::texcodec::cache_dir()?.parent()?.join("planets"))
}

/// The map of a planet: made (about half a minute on eight cores), or as it was made before.
pub fn get(seed: u32, radius: f64, rules: &GeoRules) -> Arc<PlanetMap> {
    let id = key(seed, radius, rules);
    let have = || MADE.lock().unwrap().iter().find(|m| m.id == id).cloned();
    if let Some(m) = have() {
        return m;
    }
    let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = have() {
        return m;
    }
    let file = dir().map(|d| d.join(format!("{id:016x}.png")));
    let t0 = std::time::Instant::now();
    let (map, fresh) = match file.as_deref().and_then(load) {
        Some(m) => (m, false),
        None => {
            let say = |s: &str, k: f32| *DOING.lock().unwrap() = Some((s.to_string(), k));
            (geology::generate(seed, radius, rules, &say), true)
        }
    };
    *DOING.lock().unwrap() = None;
    log::info!("planet map {id:016x} (seed {seed}): {} in {:.1} s", if fresh { "simulated" } else { "loaded" }, t0.elapsed().as_secs_f32());
    let m = Arc::new(PlanetMap::new(id, seed, radius as f32, rules.clone(), map));
    if let (true, Some(f)) = (fresh, file) {
        let m = m.clone();
        std::thread::spawn(move || {
            if let Err(e) = save(&f, &m) {
                log::warn!("planet map not kept: {e}");
            }
        });
    }
    let mut made = MADE.lock().unwrap();
    // (the ones no planet uses any more go when a fourth comes)
    if made.len() >= 3 {
        made.retain(|m| Arc::strong_count(m) > 1);
    }
    made.push(m.clone());
    m
}

/// Land, water and the overview (plate; uplift and rain as 16-bit steps) one under the other, in one picture.
fn save(file: &std::path::Path, m: &PlanetMap) -> Result<(), String> {
    use image::ImageEncoder;
    let d = file.parent().ok_or("no folder")?;
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    let mut px: Vec<u16> = Vec::with_capacity(W * (2 * H + 128) * 4);
    for v in [&m.land, &m.water] {
        px.extend_from_slice(bytemuck::cast_slice(v));
    }
    let o = &m.overview;
    for i in 0..geology::CW * geology::CH {
        px.extend([o.plate[i] as u16, (o.uplift[i] * 8192.0 + 32768.0).clamp(0.0, 65535.0) as u16, o.rain[i].clamp(0.0, 65535.0) as u16, 0]);
    }
    let rows = px.len() / 4 / W;
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    let out = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?);
    image::codecs::png::PngEncoder::new_with_quality(out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub)
        .write_image(bytemuck::cast_slice(&px), W as u32, rows as u32, image::ExtendedColorType::Rgba16)
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())?;
    // (the twelve newest stay)
    let mut all: Vec<_> = std::fs::read_dir(d).map_err(|e| e.to_string())?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "png")).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort();
    for (_, p) in all.iter().rev().skip(12) {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

fn load(file: &std::path::Path) -> Option<GeoMap> {
    let mut r = image::ImageReader::open(file).ok()?;
    r.set_format(image::ImageFormat::Png);
    r.no_limits();
    let im = r.decode().ok()?.into_rgba16();
    let (n, o) = (W * H, geology::CW * geology::CH);
    if im.width() as usize != W || im.as_raw().len() != (2 * n + o) * 4 {
        return None;
    }
    let px: &[[u16; 4]] = bytemuck::cast_slice(im.as_raw());
    let ov = &px[2 * n..];
    Some(GeoMap {
        land: px[..n].to_vec(),
        water: px[n..2 * n].to_vec(),
        overview: Overview { plate: ov.iter().map(|p| p[0] as u8).collect(), uplift: ov.iter().map(|p| (p[1] as f32 - 32768.0) / 8192.0).collect(), rain: ov.iter().map(|p| p[2] as f32).collect() },
    })
}

/// The map a frame's planet is drawn from (one at a time is on the GPU).
#[derive(Clone)]
pub enum MapSrc {
    /// the real Earth's (earth.rs)
    Earth,
    Simulated(Arc<PlanetMap>),
}

impl MapSrc {
    pub fn id(&self) -> u64 {
        match self {
            MapSrc::Earth => 1,
            MapSrc::Simulated(m) => m.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen::{self, hashf3, BodyData};
    use glam::DVec3;

    fn body() -> &'static BodyData {
        static B: std::sync::OnceLock<BodyData> = std::sync::OnceLock::new();
        B.get_or_init(|| {
            let (t, b) = procgen::preset("simulated", 320_000.0).unwrap();
            BodyData::compile("t", 320_000.0, 244, &t, &b).unwrap()
        })
    }

    fn latlon(x: f64, y: f64) -> DVec3 {
        crate::universe::dir_from_latlon(90.0 - y * 180.0 / H as f64, x * 360.0 / W as f64 - 180.0)
    }

    /// The octant arithmetic finds the cell that trigonometry does, all round the globe.
    #[test]
    fn cells_are_where_the_angles_say() {
        for k in 0..20_000 {
            let (x, y) = (hashf3(k, 1, 0, 3) as f64 * W as f64, (0.02 + 0.96 * hashf3(k, 2, 0, 3) as f64) * H as f64);
            let (c, f) = cell_of(latlon(x, y).as_vec3());
            let (gx, gy) = (c.x as f64 + f.x as f64, c.y as f64 + f.y as f64);
            let dx = (gx - x + W as f64 / 2.0).rem_euclid(W as f64) - W as f64 / 2.0;
            assert!(dx.abs() < 0.05 && (gy - y).abs() < 0.05, "{x} {y}: {gx} {gy}");
        }
    }

    /// Every river of the map runs downhill, without a circle, to the sea, to a lake, or into a bigger river.
    #[test]
    fn rivers_run_down_to_the_sea_or_a_lake() {
        let m = body().geo.as_ref().unwrap();
        let mut n = 0;
        for i in 0..W * H {
            let t = m.water[i];
            if t[1] & 8 == 0 {
                continue;
            }
            n += 1;
            let d = NB[(t[1] & 7) as usize];
            let j = PlanetMap::i(IVec2::new((i % W) as i32 + d.0, (i / W) as i32 + d.1));
            let u = m.water[j];
            let sea = (m.land[j][0] as f32) < OFFSET;
            assert!(sea || u[3] > 0 || u[1] & 8 != 0, "a river ends on dry land at cell {i}");
            assert!(u[1] & 8 == 0 || u[0] <= t[0], "a river runs uphill at cell {i}: {} to {}", t[0], u[0]);
        }
        assert!(n > 50_000, "{n} river cells");
    }

    /// The ground at a river's line lies under its water, and its water nowhere stands above dry ground beside it.
    #[test]
    fn water_lies_in_its_bed() {
        let b = body();
        let m = b.geo.as_ref().unwrap();
        let (mut wet, mut spill, mut n) = (0, 0, 0);
        for k in 0..400_000 {
            let i = (hashf3(k, 5, 0, 9) * (W * H) as f32) as usize;
            if m.water[i][1] & 8 == 0 || m.water[i][2] < 100 {
                continue;
            }
            let w = m.water[i][1];
            let (x, y) = ((i % W) as f64 + ((w >> 4) & 63) as f64 / 63.0, (i / W) as f64 + (w >> 10) as f64 / 63.0);
            // (the bends move the line: look for it round the node)
            let c = latlon(x, y);
            let (t1, t2) = procgen::tangent_basis(c.as_vec3());
            let (mut near, mut worst) = ((f32::MAX, 0.0f32, 0.0f32), 0.0f32);
            for a in -12..=12 {
                for o in -12..=12 {
                    let d = (c + (t1.as_dvec3() * a as f64 + t2.as_dvec3() * o as f64) * (14.0 / b.radius)).normalize();
                    let p = WPos::from_d(d * b.radius);
                    let g = m.at(p, d.as_vec3(), true);
                    let (h, r) = b.height_river(p, d.as_vec3(), procgen::Stamps::none());
                    if g.d < near.0 && g.e[0] > 3.0 && g.lake == 0.0 {
                        near = (g.d, h, r.wl);
                    }
                    // (on the flood plain beside the water)
                    if g.d > g.hw + 2.0 && g.d < 1.6 * g.hw + 4.0 && g.lake == 0.0 && g.e[0] > 3.0 {
                        worst = worst.max(r.wl - h);
                    }
                }
            }
            if near.0 < 3.0 {
                n += 1;
                wet += (near.1 < near.2) as u32;
                spill += (worst > 0.3) as u32;
            }
            if n >= 60 {
                break;
            }
        }
        assert!(n >= 40, "only {n} river places found");
        assert!(wet as f32 >= 0.95 * n as f32, "{wet} of {n} river lines are under water");
        assert!(spill as f32 <= 0.05 * n as f32, "{spill} of {n} rivers spill over their banks");
    }

    /// The shader's ground and water are the CPU's, over the whole layer stack.
    #[test]
    fn gpu_ground_matches_the_cpu() {
        use wgpu::util::DeviceExt;
        let b = body();
        let m = b.geo.as_ref().unwrap();
        let mut pts: Vec<DVec3> = vec![];
        for k in 0.. {
            if pts.len() >= 4000 {
                break;
            }
            let (x, y) = (hashf3(k, 1, 0, 7) as f64 * W as f64, (0.03 + 0.94 * hashf3(k, 2, 0, 7) as f64) * H as f64);
            let i = y as usize * W + x as usize;
            // (half of them by rivers and lakes)
            if k % 2 == 0 || m.water[i][1] & 8 != 0 || m.water[i][3] > 0 {
                pts.push(latlon(x, y));
            }
        }
        let _gpu = crate::robust::gpu_test();
        let instance = crate::robust::gpu_instance();
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: wgpu::Limits::default(), experimental_features: wgpu::ExperimentalFeatures::disabled(), memory_hints: wgpu::MemoryHints::Performance, trace: wgpu::Trace::Off })).unwrap();
        let entry = r#"
struct ParIn { i: vec4i, f: vec4f, up: vec4f };
@group(1) @binding(0) var<storage, read> par_in: array<ParIn>;
@group(1) @binding(1) var<storage, read_write> par_out: array<vec4f>;
@compute @workgroup_size(64) fn parity(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= arrayLength(&par_in)) { return; }
    let q = par_in[id.x];
    g_lmin = 0.0;
    g_octcap = 99u;
    let s = terrain_layers_raw(0u, WPos(q.i.xyz, q.f.xyz), q.up.xyz);
    par_out[id.x] = vec4f(s.h, g_wl, g_alp, s.mtn);
}
"#;
        let planet = include_str!("../shaders/planet.wgsl").replace(crate::renderer::GEO_OFF, crate::renderer::GEO_ON);
        let src = format!("{}\n{planet}\n{}\n{entry}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/lighting.wgsl"));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("geo parity"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &module, entry_point: Some("parity"), compilation_options: Default::default(), cache: None });
        // the body's part of the planets block that the layers read
        let mut pl = vec![0u8; crate::renderer::PLANETS_SIZE as usize];
        let mut put = |at: usize, v: u32| pl[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(12, (b.radius as f32).to_bits());
        put(28, b.sea_level.to_bits());
        put(44, f32::from_bits(b.seed).to_bits());
        put(76, 1 | 16 | ((b.crest * 256.0) as u32) << 8);
        put(92, b.base.to_bits());
        put(100, b.layers.len() as u32);
        pl[8 * 272..8 * 272 + b.layers.len() * 64].copy_from_slice(bytemuck::cast_slice(&b.layers));
        let pb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &pl, usage: wgpu::BufferUsages::UNIFORM });
        let input: Vec<[f32; 12]> = pts.iter().map(|d| {
            let (p, u) = (WPos::from_d(*d * b.radius), d.as_vec3());
            let i = |v: i32| f32::from_bits(v as u32);
            [i(p.i.x), i(p.i.y), i(p.i.z), 0.0, p.f.x, p.f.y, p.f.z, 0.0, u.x, u.y, u.z, 0.0]
        }).collect();
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&input), usage: wgpu::BufferUsages::STORAGE });
        let size = (pts.len() * 16) as u64;
        let ob = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let view = crate::renderer::Renderer::map_texture(&device, &queue, &MapSrc::Simulated(m.clone())).create_view(&Default::default());
        let g0 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 9, resource: pb.as_entire_binding() }, wgpu::BindGroupEntry { binding: 13, resource: wgpu::BindingResource::TextureView(&view) }] });
        let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(1), entries: &[wgpu::BindGroupEntry { binding: 0, resource: ib.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: ob.as_entire_binding() }] });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipe);
            pass.set_bind_group(0, &g0, &[]);
            pass.set_bind_group(1, &g1, &[]);
            pass.dispatch_workgroups((pts.len() as u32).div_ceil(64), 1, 1);
        }
        enc.copy_buffer_to_buffer(&ob, 0, &read, 0, size);
        queue.submit(Some(enc.finish()));
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let out: Vec<[f32; 4]> = bytemuck::cast_slice(&slice.get_mapped_range().expect("map")).to_vec();
        let mut bad = vec![];
        for (d, o) in pts.iter().zip(&out) {
            let (s, r, alp) = b.height_layers_raw(WPos::from_d(*d * b.radius), d.as_vec3(), u32::MAX, None);
            if (s.h - o[0]).abs() > 0.15 || (r.wl - o[1]).abs() > 0.15 || (alp - o[2]).abs() > 0.01 {
                bad.push(format!("{:?}: ground {} / {}, water {} / {}, range {alp} / {}", crate::universe::latlon_from_dir(*d), s.h, o[0], r.wl, o[1], o[2]));
            }
        }
        // (a waterfall's edge or a crag's wall may turn a rounding into decimetres)
        assert!(bad.len() * 200 < pts.len(), "{} of {} places differ (CPU / GPU):\n{}", bad.len(), pts.len(), bad[..bad.len().min(12)].join("\n"));
    }

    /// The place on the map is exact close by: steps of ten centimetres are steps of ten centimetres (32 bit angles alone
    /// jumped by some three), and the anchors do not show.
    #[test]
    fn places_on_the_map_are_exact_close_by() {
        let r = 320_000.0f64;
        let cells = 2048.0 / std::f64::consts::PI;
        for n in 0..400 {
            let (lat, lon) = (-1.35 + 2.7 * (n as f64 * 0.618_034).fract(), -3.1 + 6.2 * (n as f64 * 0.754_878).fract());
            let at = |k: f64| {
                let (la, lo) = (lat + k * 0.06 / r, lon + k * 0.08 / (r * lat.cos()));
                DVec3::new(lo.sin() * la.cos(), la.sin(), -lo.cos() * la.cos())
            };
            let far = |d: DVec3| -> glam::DVec2 {
                let (c, f) = cell_at(WPos::from_d(d * r));
                (c.as_dvec2() + f.as_dvec2()) / cells * r
            };
            let (c0, f0) = cell_of(at(0.0).as_vec3());
            let old: glam::DVec2 = (c0.as_dvec2() + f0.as_dvec2()) / cells * r;
            assert!((far(at(0.0)) - old).abs().max_element() < 0.4, "{lat} {lon}: {} {old}", far(at(0.0)));
            let mut good = 0;
            for k in 0..20 {
                let s = far(at(k as f64 + 1.0)) - far(at(k as f64));
                let off = ((s.x.abs() * lat.cos() - 0.08).abs()).max((s.y.abs() - 0.06).abs());
                assert!(off < 0.25, "{lat} {lon}: step {s}");
                good += (off < 0.002) as i32;
            }
            // (at an anchor's border alone there may be a step as large as the angles' own error)
            assert!(good >= 18, "{lat} {lon}: only {good} of 20 steps are exact");
        }
    }

    /// The rules do what they say, and the same rules give the same planet.
    #[test]
    fn rules_shape_the_planet() {
        let none = |_: &str, _: f32| {};
        let share = |m: &GeoMap| m.land.iter().enumerate().map(|(i, t)| if t[0] as f32 > OFFSET { (std::f32::consts::PI * ((i / W) as f32 + 0.5) / H as f32).sin() } else { 0.0 }).sum::<f32>() / (W * H) as f32 * std::f32::consts::FRAC_PI_2;
        let wet = GeoRules { ocean: 0.8, features: vec![geology::Feature { kind: geology::FeatureKind::Land, path: vec![[0.0, 0.0]], width_km: 60.0, strength: 1.5 }], ..Default::default() };
        let a = geology::generate(11, 320_000.0, &wet, &none);
        assert!((0.10..0.34).contains(&share(&a)), "land {}", share(&a));
        let mid = H / 2 * W + W / 2;
        assert!(a.land[mid][0] as f32 > OFFSET, "the land asked for at 0, 0 is not there");
        let b = geology::generate(11, 320_000.0, &wet, &none);
        assert!(a.land == b.land && a.water == b.water, "the same seed gave another planet");
        assert!(GeoRules::patched(None, &serde_json::json!({"ocean": 2})).is_err());
        assert!(GeoRules::patched(None, &serde_json::json!({"oceans": 0.5})).is_err());
        assert_eq!(GeoRules::patched(Some(&wet), &serde_json::json!({"age": 2})).unwrap(), GeoRules { age: 2.0, ..wet });
    }
}
