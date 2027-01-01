//! The moving surface of the sea: swell on open water and surf on its shores. Twin of the swell functions in
//! shaders/water.wgsl, which draw it; here it is read by the player (swimming, the camera under water) and by
//! floating bodies, so that what floats rides the waves that are drawn.
//!
//! - **Swell**: four long-crested waves running in four directions (plane waves through the body, so their crests
//!   curve with the planet), 17 to 71 m long, each travelling at its deep-water speed. They grow with the `wind`
//!   setting, the long ones faster, and need deep water: open sea has the long swell, shallow and sheltered water
//!   (lakes, bays, the shelf) only the short chop. Crests are sharper than troughs.
//! - **Surf**: on every shore, breakers run in along the lines of equal depth every 7.5 s, steepen and break in
//!   the last metre, and send a sheet of water up the beach and back (the swash). They need deep water near by: a bay
//!   a metre or two deep all over has none, only a small lapping at its edge (`reach`).
//!
//! Rivers have neither (their water runs above the sea). Heights are metres above the still water level.

use crate::procgen::{BodyData, Stamps};
use glam::DVec3;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::time::Instant;

/// The swell's waves: directions (body frame), lengths (m) and heights (m, half the crest-to-trough height, at
/// `wind` 1). Twin of SWELL_DIR, SWELL_LEN and SWELL_AMP in water.wgsl.
pub const SWELL_DIR: [[f32; 3]; 4] = [[0.6, 0.48, 0.64], [-0.70, 0.10, 0.707], [0.27, -0.66, -0.70], [-0.57, -0.58, 0.58]];
pub const SWELL_LEN: [f32; 4] = [71.0, 43.0, 29.0, 17.0];
pub const SWELL_AMP: [f32; 4] = [0.26, 0.16, 0.10, 0.055];
/// The surf: how often a breaker comes in (s), the depth between two breakers (m).
pub const SURF_PERIOD: f32 = 7.5;
pub const SURF_SPACING: f32 = 1.1;

const G: f32 = 9.81;
const TAU: f32 = std::f32::consts::TAU;

fn ss(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn freq(j: usize) -> f64 {
    ((G as f64) / (std::f64::consts::TAU * SWELL_LEN[j] as f64)).sqrt()
}

/// How far each wave of the swell has run at time `t` (s), in cycles 0..1: the shaders get these
/// (`Globals::swell`), so that the clock never has to be read in single precision.
pub fn phases(t: f64) -> [f32; 4] {
    std::array::from_fn(|j| (t * freq(j)).rem_euclid(1.0) as f32)
}

/// How far the surf has run at time `t`, in cycles 0..1 (`Globals::swell2`.x).
pub fn surf_phase(t: f64) -> f32 {
    (t / SURF_PERIOD as f64).rem_euclid(1.0) as f32
}

/// Where wave `j` is at body-frame position `p` (on the datum sphere): cycles, before its phase in time.
/// Twin of swell_cycles in water.wgsl, which adds up the three axes separately in single precision.
fn wave_cycles(j: usize, p: DVec3) -> f64 {
    let d = DVec3::new(SWELL_DIR[j][0] as f64, SWELL_DIR[j][1] as f64, SWELL_DIR[j][2] as f64);
    d.dot(p) / SWELL_LEN[j] as f64
}

/// The shape of a wave for unit amplitude: sharper crests (1.25) than troughs (-0.75).
pub fn wave_shape(c: f32) -> f32 {
    let ph = c * TAU;
    ph.sin() - 0.25 * (2.0 * ph).cos()
}

/// The height of wave `j` at a place, before its shape: wind (`wind`, the setting), the depth of the water, and
/// how square to the vertical the wave's direction is (a plane wave seen where it runs straight up the vertical
/// would be rings; it is faded out there).
pub fn wave_amp(j: usize, up: [f32; 3], depth: f32, wind: f32) -> f32 {
    let d = SWELL_DIR[j];
    let du = d[0] * up[0] + d[1] * up[1] + d[2] * up[2];
    let tang = (1.0 - du * du).max(0.0).sqrt();
    let w = wind.clamp(0.0, 4.0);
    SWELL_AMP[j] * w.powf(1.4 - 0.15 * j as f32) * ss(0.3, 0.3 + SWELL_LEN[j] * 0.35, depth) * ss(0.3, 0.7, tang)
}

/// The surf's breakers and swash at a place: `depth` of the still water (negative on land), `along`: the
/// place's own offset in the breakers' timing (`surf_along`), `reach`: whether deep water lies near (`reach`).
pub fn surf(depth: f32, tc: f32, along: f32, wind: f32, reach: f32) -> f32 {
    let w = wind.clamp(0.0, 3.0);
    let u = (depth / SURF_SPACING + tc + along).rem_euclid(1.0);
    let crest = (0.5 + 0.5 * (TAU * u).cos()).powi(6);
    let breaker = 0.48 * w.min(1.0 + 0.5 * (w - 1.0).max(0.0)) * crest * ss(0.15, 0.9, depth) * (1.0 - ss(2.0, 4.0, depth));
    let v = (tc + along + 0.05).rem_euclid(1.0);
    let sw = ss(0.0, 0.15, v) * (1.0 - ss(0.15, 0.95, v));
    // (up the beach as far as the wave can lift the water: no further than half a metre above the still level)
    let swash = 0.30 * w * sw * (1.0 - ss(0.0, 1.0, depth)) * ss(-0.5, -0.05, depth);
    breaker * reach + swash * (0.35 + 0.65 * reach)
}

/// A shore's own offset in the breakers' timing (cycles), so that they do not all come in at once along it.
pub fn surf_along(p: DVec3) -> f32 {
    let a = (p.dot(DVec3::new(0.48, 0.6, -0.64)) / 37.0).rem_euclid(1.0) as f32;
    let b = (p.dot(DVec3::new(-0.8, 0.36, 0.48)) / 23.0).rem_euclid(1.0) as f32;
    0.15 * (a * TAU).sin() + 0.10 * (b * TAU).sin()
}

/// The height of the sea's surface above its still level at body-frame position `p` (on the datum sphere), where the
/// still water is `depth` metres deep (negative on land: the swash runs up the beach) and lies `above_sea` metres
/// above the sea (a river: no waves). `t`: the clock (s), `wind`: the setting, `reach`: see `reach`.
pub fn offset(p: DVec3, depth: f32, above_sea: f32, t: f64, wind: f32, reach: f32) -> f32 {
    if above_sea > 0.01 || p.length_squared() < 1.0 {
        return 0.0;
    }
    let up = p.normalize().as_vec3().to_array();
    let ph = phases(t);
    let mut h = 0.0;
    for j in 0..4 {
        let a = wave_amp(j, up, depth, wind);
        if a > 0.0 {
            h += a * wave_shape((wave_cycles(j, p) - ph[j] as f64).rem_euclid(1.0) as f32);
        }
    }
    h + surf(depth, surf_phase(t), surf_along(p), wind, reach)
}

/// How far out a shore's waves are looked for (m), and the depth there (m) below which none come in and from which
/// they come in full. Twin of `WBed::reach` in water.wgsl.
const REACH_LOOK: f64 = 60.0;
const REACH_DEPTH: [f32; 2] = [2.4, 3.6];
/// In how many of the eight directions there must be water (half a metre of it) for any, and for all, of the surf: three lie
/// over the sea from a straight beach, one or two from a pool at the end of an inlet.
const REACH_OPEN: [f32; 2] = [1.4, 3.0];

/// How much of the surf comes in at `dir` (0..1): the share its shore has by the deepest water 60 m off, in eight
/// directions. Only the strip where the surf runs asks for it (`depth`: of the still water there, negative on land).
/// Kept for a few seconds per place of 4 m, as what floats there asks many times a frame.
pub fn reach(data: &BodyData, stamps: &Stamps, dir: DVec3, depth: f32) -> f32 {
    if !(-0.6..=3.5).contains(&depth) {
        return 1.0;
    }
    type Key = (usize, usize, [i64; 3]);
    thread_local! {
        static KNOWN: RefCell<(Option<Instant>, FxHashMap<Key, f32>)> = RefCell::new((None, FxHashMap::default()));
    }
    let cell = (dir * (data.radius / 4.0)).round();
    let key = (data as *const BodyData as usize, stamps as *const Stamps as usize, [cell.x as i64, cell.y as i64, cell.z as i64]);
    KNOWN.with_borrow_mut(|(since, known)| {
        // (forgotten now and then: the ground may have been edited, or be another world's)
        if since.is_none_or(|s| s.elapsed().as_secs() >= 5) {
            known.clear();
            *since = Some(Instant::now());
        }
        *known.entry(key).or_insert_with(|| {
            let up = cell.normalize();
            let (a, b) = up.any_orthonormal_pair();
            let (low, open) = (0..8).fold((f32::MAX, 0.0), |(low, open), i| {
                let (s, c) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
                let h = data.height_dir((up * data.radius + (a * c + b * s) * REACH_LOOK).normalize(), stamps);
                (low.min(h), open + if h <= data.sea_level - 0.5 { 1.0 } else { 0.0 })
            });
            ss(REACH_DEPTH[0], REACH_DEPTH[1], data.sea_level - low) * ss(REACH_OPEN[0], REACH_OPEN[1], open)
        })
    })
}

/// The height of the sea's surface above its still level `level` at `dir` of a body, over `depth` metres of still water:
/// `offset` with what the shore there lets in.
pub fn lift(data: &BodyData, stamps: &Stamps, dir: DVec3, depth: f32, level: f32, t: f64, wind: f32) -> f32 {
    let above_sea = level - data.sea_level;
    if above_sea > 0.01 {
        return 0.0;
    }
    offset(dir * data.radius, depth, above_sea, t, wind, reach(data, stamps, dir, depth))
}

/// Mist at the foot of the waterfalls near the player: a slow scan of the ground around the player finds the
/// rivers' drops (`procgen::river_steps`), and each gets a `waterfall_mist` emitter where it lands. The scan
/// starts again when the player has moved on; emitters of falls left behind fade out.
#[derive(Default)]
pub struct Falls {
    /// the scan: its centre (site x, z), how far it has got, the falls found so far (site x, z, water level, drop)
    centre: Option<(f64, f64)>,
    next: usize,
    /// the water level at each point of the scan where a river runs above the sea (NaN elsewhere), and whether
    /// it is on a drop
    grid: Vec<f32>,
    drop: Vec<bool>,
    /// the mist emitters running: (id, site x, z)
    pub mist: Vec<(u32, f64, f64)>,
}

/// The scan: a square of FALLS_N x FALLS_N points FALLS_STEP m apart, FALLS_PER_FRAME of them a frame.
const FALLS_N: usize = 61;
const FALLS_STEP: f64 = 8.0;
const FALLS_PER_FRAME: usize = 24;
const FALLS_MAX: usize = 6;

impl Falls {
    /// The nearest running water of the last scan: metres to it, and whether it falls there.
    pub fn nearest(&self, x: f64, z: f64) -> Option<(f64, bool)> {
        let (cx, cz) = self.centre?;
        let half = (FALLS_N / 2) as f64;
        let mut best: Option<(f64, bool)> = None;
        for (i, wl) in self.grid.iter().enumerate().filter(|(_, wl)| !wl.is_nan()) {
            let _ = wl;
            let (px, pz) = (cx + ((i % FALLS_N) as f64 - half) * FALLS_STEP, cz + ((i / FALLS_N) as f64 - half) * FALLS_STEP);
            // (a fall is heard from further off than a brook)
            let d = (px - x).hypot(pz - z) * if self.drop[i] { 0.5 } else { 1.0 };
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, self.drop[i]));
            }
        }
        best
    }
}

pub fn falls_tick(e: &mut crate::engine::Engine) {
    let fb = e.frame_body;
    let d = e.body().clone();
    let site = e.site();
    let pl = site.to_local(e.player.pos);
    let (px, pz) = (pl.x, pl.z);
    // (only on a body with rivers, near the ground)
    let rivers = d.has_water && d.layers.iter().any(|l| (l.u[0] >> 16) & 0xff == 3);
    if !rivers || pl.y - (d.sea_level as f64) > 600.0 || e.settings.style == "lowpoly" {
        for (id, _, _) in e.falls.mist.drain(..) {
            if let Some(em) = e.particles.emitters.get_mut(&id) {
                em.running = false;
            }
        }
        e.falls.centre = None;
        return;
    }
    let f = &mut e.falls;
    match f.centre {
        Some((cx, cz)) if (cx - px).hypot(cz - pz) < 120.0 => {}
        _ => {
            f.centre = Some((px, pz));
            f.next = 0;
            f.grid = vec![f32::NAN; FALLS_N * FALLS_N];
            f.drop = vec![false; FALLS_N * FALLS_N];
        }
    }
    let (cx, cz) = f.centre.unwrap();
    let stamps = e.body_stamps[fb].clone();
    let half = (FALLS_N / 2) as f64;
    if f.next >= FALLS_N * FALLS_N {
        return;
    }
    let end = (f.next + FALLS_PER_FRAME).min(FALLS_N * FALLS_N);
    for i in f.next..end {
        let (x, z) = (cx + ((i % FALLS_N) as f64 - half) * FALLS_STEP, cz + ((i / FALLS_N) as f64 - half) * FALLS_STEP);
        let dir = site.dir(x, z);
        let (h, r) = d.height_river(crate::procgen::WPos::from_d(dir * d.radius), dir.as_vec3(), &stamps);
        if h < r.wl && r.wl > d.sea_level + 0.5 {
            f.grid[i] = r.wl;
            f.drop[i] = r.fall > 0.02;
        }
    }
    f.next = end;
    if end < FALLS_N * FALLS_N {
        return;
    }
    // the scan is done: the drops that are falls (the water 1.5 m lower within one step: not rapids), one place for each
    // at its foot (the lowest water of the drop), the nearest first
    let mut found = vec![];
    for i in 0..FALLS_N * FALLS_N {
        let wl = f.grid[i];
        let (ix, iz) = (i % FALLS_N, i / FALLS_N);
        let steep = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
            let (jx, jz) = (ix as i32 + dx, iz as i32 + dz);
            (0..FALLS_N as i32).contains(&jx) && (0..FALLS_N as i32).contains(&jz) && (f.grid[jz as usize * FALLS_N + jx as usize] - wl).abs() > 1.5
        });
        if f.drop[i] && steep {
            found.push(((ix as f64 - half) * FALLS_STEP + cx, (iz as f64 - half) * FALLS_STEP + cz, wl));
        }
    }
    let mut spots: Vec<(f64, f64, f32)> = vec![];
    found.sort_by(|a, b| a.2.total_cmp(&b.2));
    for (x, z, wl) in found {
        if !spots.iter().any(|s| (s.0 - x).hypot(s.1 - z) < 30.0) {
            spots.push((x, z, wl));
        }
    }
    spots.sort_by(|a, b| (a.0 - px).hypot(a.1 - pz).total_cmp(&(b.0 - px).hypot(b.1 - pz)));
    spots.truncate(FALLS_MAX);
    // keep the emitters of falls still found, start the new ones, let the others fade
    let old = std::mem::take(&mut e.falls.mist);
    let mut keep = vec![];
    for (id, x, z) in old {
        if spots.iter().any(|s| (s.0 - x).hypot(s.1 - z) < 12.0) && e.particles.emitters.contains_key(&id) {
            keep.push((id, x, z));
        } else if let Some(em) = e.particles.emitters.get_mut(&id) {
            em.running = false;
        }
    }
    for (x, z, wl) in spots {
        if keep.iter().any(|k| (k.1 - x).hypot(k.2 - z) < 12.0) {
            continue;
        }
        if let Ok(ids) = e.particles.add("waterfall_mist", &serde_json::Value::Null, [x, wl as f64 + 0.6, z], None) {
            keep.extend(ids.into_iter().map(|id| (id, x, z)));
        }
    }
    e.falls.mist = keep;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables are the shader's.
    #[test]
    fn swell_tables_match_the_shader() {
        let src = include_str!("../shaders/water.wgsl");
        let nums = |name: &str| -> Vec<f32> {
            let line = src.lines().find(|l| l.starts_with(&format!("const {name}"))).unwrap_or_else(|| panic!("{name} in water.wgsl"));
            let body = &line[line.find('(').unwrap() + 1..line.rfind(')').unwrap()];
            body.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect()
        };
        assert_eq!(nums("SWELL_LEN"), SWELL_LEN.to_vec());
        assert_eq!(nums("SWELL_AMP"), SWELL_AMP.to_vec());
        assert_eq!(nums("SWELL_DIR"), SWELL_DIR.iter().flatten().cloned().collect::<Vec<_>>());
        assert_eq!(nums("SURF_TIMING"), vec![SURF_PERIOD, SURF_SPACING]);
        for d in SWELL_DIR {
            assert!((d[0] * d[0] + d[1] * d[1] + d[2] * d[2] - 1.0).abs() < 0.01, "{d:?} is not a unit vector");
        }
    }

    #[test]
    fn swell_grows_with_wind_and_depth_and_rivers_are_still() {
        let r = 320_000.0;
        let p = DVec3::new(0.3, 0.5, 0.81).normalize() * r;
        let range = |depth: f32, wind: f32| {
            let hs: Vec<f32> = (0..400).map(|i| offset(p + DVec3::new(i as f64 * 0.7, 0.0, i as f64 * 0.3), depth, 0.0, 10.0 + i as f64 * 0.13, wind, 1.0)).collect();
            hs.iter().cloned().fold(f32::MIN, f32::max) - hs.iter().cloned().fold(f32::MAX, f32::min)
        };
        let open = range(200.0, 1.0);
        assert!(open > 0.5 && open < 2.0, "open sea in a breeze: {open} m crest to trough");
        assert!(range(200.0, 3.0) > 2.5 * open, "a gale raises it");
        assert!(range(200.0, 0.2) < 0.2 * open, "a calm sea is nearly flat");
        assert!(range(4.0, 1.0) < 0.5 * open, "shallow water has only the short waves");
        assert_eq!(offset(p, 3.0, 2.0, 5.0, 1.0, 1.0), 0.0, "a river has no waves");
        // the surf: breakers in the last metres, the swash up the beach (above the still water) and back
        let beach: Vec<f32> = (0..300).map(|i| offset(p, -0.05, 0.0, i as f64 * 0.05, 1.0, 1.0)).collect();
        assert!(beach.iter().cloned().fold(0.0, f32::max) > 0.2 && beach.iter().cloned().fold(1.0, f32::min) < 0.02, "the swash comes and goes");
        assert_eq!(offset(p, -0.05, 0.0, 3.0, 0.0, 1.0), 0.0, "no wind, no surf");
        // on a wide shallow shelf no breaker stands up, and the edge only laps
        let top = |depth: f32, reach: f32| (0..300).map(|i| surf(depth, i as f32 / 300.0, 0.0, 1.0, reach)).fold(0.0, f32::max);
        assert!(top(1.5, 1.0) > 0.4 && top(1.5, 0.0) < 0.01, "breakers need deep water near by");
        assert!(top(0.0, 0.0) > 0.03 && top(0.0, 0.0) < 0.5 * top(0.0, 1.0), "a sheltered edge laps");
    }

    /// The default world's rivers drop over waterfalls in the hills, and fork where tributaries join them.
    #[test]
    fn rivers_have_waterfalls_and_tributaries() {
        use crate::procgen::{hashf3, WPos};
        use crate::universe::{Cosmos, Site, Universe};
        let seed = 1337;
        let cosmos = Cosmos::build(Universe::new_world(seed, 320_000.0, 40.0), seed, 40.0).unwrap();
        let sp = cosmos.pick_spawn(cosmos.home);
        let d = &cosmos.bodies[cosmos.home].data;
        let site = Site::new(0, 320_000.0, sp[0], sp[1]);
        let (mut wet, mut falls, mut pools) = (0, vec![], 0);
        for i in 0..200_000 {
            let (ang, r) = (hashf3(i, 0, 0, 77) as f64 * std::f64::consts::TAU, 25_000.0 * (hashf3(i, 1, 0, 77) as f64).sqrt());
            let (x, z) = (r * ang.cos(), r * ang.sin());
            let dir = site.dir(x, z);
            let (h, rv) = d.height_river(WPos::from_d(dir * d.radius), dir.as_vec3(), crate::procgen::Stamps::none());
            if rv.d < 4.0 && h < rv.wl && rv.wl > d.sea_level + 1.0 {
                wet += 1;
                if rv.fall > 0.3 {
                    // (how far the water drops within 8 m: a fall, or rapids)
                    let drop = [(8.0, 0.0), (-8.0, 0.0), (0.0, 8.0), (0.0, -8.0)].iter().map(|(dx, dz)| {
                        let e = site.dir(x + dx, z + dz);
                        let (he, re) = d.height_river(WPos::from_d(e * d.radius), e.as_vec3(), crate::procgen::Stamps::none());
                        if he < re.wl { (re.wl - rv.wl).abs() } else { 0.0 }
                    }).fold(0.0f32, f32::max);
                    falls.push((r.round(), x.round(), z.round(), rv.wl, drop));
                }
                pools += (rv.wl - h > 2.5) as u32;
            }
        }
        falls.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!("{wet} river points above the sea, {} on a fall, {pools} deep; nearest falls (r, x, z, wl, fall): {:?}", falls.len(), &falls[..falls.len().min(8)]);
        assert!(wet > 100, "rivers near the spawn ({wet})");
        assert!(!falls.is_empty() && falls.len() * 10 < wet, "some waterfalls and rapids, on short stretches ({} of {wet})", falls.len());
    }
}
