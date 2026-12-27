//! People in the open who have no body of their own (too far off, or more of them than there are bodies): simple
//! figures of some 200 triangles, one instance each, stepping through four poses as they walk. From a roof or down a
//! long street a city looks as full as it is.

use super::genesis::d2;
use super::sim::{self, quirk};
use crate::engine::Engine;
use crate::renderer::{EntGpu, EntityDraw};
use crate::treegen::{Mesh, MAT_SOLID};
use glam::{DMat3, DVec3, Mat4, Vec3};

/// Most figures drawn at a time.
const MOST: usize = 3000;
/// Heights are looked up every so many metres.
const CELL: f32 = 1.0;
/// Four steps of a walk, and standing.
const POSES: usize = 5;
/// (top, legs, shoes) in linear colour.
const CLOTHES: [([f32; 3], [f32; 3]); 6] = [
    ([0.05, 0.06, 0.09], [0.05, 0.055, 0.075]),
    ([0.55, 0.56, 0.58], [0.06, 0.09, 0.17]),
    ([0.30, 0.07, 0.07], [0.09, 0.09, 0.10]),
    ([0.12, 0.20, 0.34], [0.22, 0.18, 0.12]),
    ([0.16, 0.20, 0.13], [0.07, 0.10, 0.18]),
    ([0.42, 0.33, 0.20], [0.04, 0.04, 0.045]),
];
const SKIN: [[f32; 3]; 3] = [[0.55, 0.36, 0.27], [0.34, 0.19, 0.12], [0.12, 0.065, 0.045]];
const HAIR: [[f32; 3]; 3] = [[0.10, 0.06, 0.03], [0.02, 0.015, 0.012], [0.28, 0.26, 0.24]];

#[derive(Default)]
pub struct Heights {
    at: rustc_hash::FxHashMap<(i32, i32), f32>,
    key: usize,
}

/// A tapered six-sided tube with closed ends.
fn tube(m: &mut Mesh, a: Vec3, b: Vec3, ra: [f32; 2], rb: [f32; 2], col: [f32; 3]) {
    let ax = (b - a).normalize_or(Vec3::Y);
    let u = ax.cross(Vec3::Z).normalize_or(Vec3::X);
    let w = u.cross(ax);
    let c = Vec3::from(col);
    let ring = |m: &mut Mesh, p: Vec3, r: [f32; 2], along: f32| -> Vec<u32> {
        (0..6)
            .map(|k| {
                let (s, co) = (k as f32 / 6.0 * std::f32::consts::TAU).sin_cos();
                let n = u * co / r[0].max(0.01) + w * s / r[1].max(0.01);
                m.vert_ex(p + u * co * r[0] + w * s * r[1], n.normalize_or_zero() + ax * along, c, 0.0, [0.0; 2], MAT_SOLID, 1.0, 0, 0)
            })
            .collect()
    };
    let (ia, ib) = (ring(m, a, ra, -0.3), ring(m, b, rb, 0.3));
    for k in 0..6 {
        let n = (k + 1) % 6;
        m.indices.extend([ia[k], ib[k], ib[n], ia[k], ib[n], ia[n]]);
    }
    for k in 1..5 {
        m.indices.extend([ia[0], ia[k], ia[k + 1], ib[0], ib[k + 1], ib[k]]);
    }
}

/// A person 1.75 m tall who faces +z. `pose`: 0 to 3 through a stride, 4 standing.
pub fn mesh(female: bool, clothes: usize, pose: usize) -> Mesh {
    let mut m = Mesh::default();
    let (top, legs) = CLOTHES[clothes % CLOTHES.len()];
    let (skin, hair) = (SKIN[(clothes * 2 + female as usize) % 3], HAIR[(clothes + female as usize * 2) % 3]);
    let v = Vec3::new;
    // how far the left foot is ahead, and how high the foot in the air is
    let (swing, lift): (f32, f32) = [(0.30, 0.0), (0.02, 0.12), (-0.30, 0.0), (-0.02, 0.12), (0.0, 0.0)][pose % POSES];
    let shoulders = if female { 0.17 } else { 0.20 };
    for side in [-1.0f32, 1.0] {
        let ahead = swing * side;
        let up = if (pose == 1 && side < 0.0) || (pose == 3 && side > 0.0) { lift } else { 0.0 };
        let hip = v(side * 0.09, 0.92, 0.0);
        let foot = v(side * 0.09, 0.09 + up, ahead - up * 0.8);
        let knee = (hip + foot) * 0.5 + v(0.0, 0.0, 0.05 + up * 1.3);
        tube(&mut m, knee, hip, [0.06, 0.065], [0.085, 0.09], legs);
        tube(&mut m, foot, knee, [0.045, 0.05], [0.06, 0.065], legs);
        tube(&mut m, foot + v(0.0, -0.05, -0.06), foot + v(0.0, -0.06, 0.17), [0.045, 0.045], [0.04, 0.025], [0.02, 0.018, 0.016]);
        // the arm goes with the other leg
        let shoulder = v(side * shoulders, 1.40, 0.0);
        let elbow = v(side * (shoulders + 0.05), 1.14, -ahead * 0.35);
        let hand = v(side * (shoulders + 0.04), 0.88, -ahead * 0.75 + 0.05);
        tube(&mut m, elbow, shoulder, [0.04, 0.04], [0.055, 0.055], top);
        tube(&mut m, hand, elbow, [0.03, 0.03], [0.04, 0.04], top);
        tube(&mut m, hand + v(0.0, -0.09, 0.01), hand, [0.022, 0.03], [0.026, 0.032], skin);
    }
    let waist = if female { 0.125 } else { 0.145 };
    tube(&mut m, v(0.0, 0.88, 0.0), v(0.0, 1.08, 0.0), [0.155, 0.11], [waist, 0.095], legs);
    tube(&mut m, v(0.0, 1.02, 0.0), v(0.0, 1.30, 0.0), [waist + 0.01, 0.10], [shoulders - 0.01, 0.12], top);
    tube(&mut m, v(0.0, 1.30, 0.0), v(0.0, 1.47, 0.0), [shoulders - 0.01, 0.12], [0.07, 0.065], top);
    tube(&mut m, v(0.0, 1.45, 0.0), v(0.0, 1.56, 0.01), [0.05, 0.05], [0.05, 0.05], skin);
    tube(&mut m, v(0.0, 1.53, 0.02), v(0.0, 1.64, 0.02), [0.055, 0.07], [0.075, 0.092], skin);
    tube(&mut m, v(0.0, 1.62, 0.0), v(0.0, 1.76, -0.01), [0.08, 0.10], [0.045, 0.06], hair);
    if female {
        tube(&mut m, v(0.0, 1.42, -0.07), v(0.0, 1.66, -0.05), [0.06, 0.03], [0.075, 0.06], hair);
    }
    m
}

/// Who, where, facing where, walking, and the cell of the heights they stand in.
type Placed = (u32, [f32; 2], [f32; 2], bool, (i32, i32));
type Drawn = (EntityDraw, Option<crate::movers::Seen>);

/// What one piece of the list gives: draws, how they moved, and who is still in want of a height.
#[derive(Default)]
struct Part {
    ents: Vec<EntityDraw>,
    seen: Vec<crate::movers::Seen>,
    want: Vec<Placed>,
}

impl Part {
    fn put(&mut self, drawn: Option<Drawn>) {
        if let Some((d, seen)) = drawn {
            self.ents.push(d);
            self.seen.extend(seen);
        }
    }
}

/// Draw them, where the simulation has them now.
pub fn draw(e: &mut Engine, b2r: DMat3, center: DVec3, ents: &mut Vec<EntityDraw>) {
    if e.population.figures.is_empty() || !e.population.settings.enabled {
        return;
    }
    let t0 = std::time::Instant::now();
    let now = super::now_hours(e);
    let fb = e.frame_body;
    let site = e.sites[fb];
    let key = std::sync::Arc::as_ptr(&e.body_stamps[fb]) as usize ^ (std::sync::Arc::as_ptr(&e.vehicles.decks) as usize).rotate_left(17) ^ fb;
    let mut heights = std::mem::take(&mut e.population.heights);
    if heights.key != key || heights.at.len() > 60_000 {
        heights = Heights { at: Default::default(), key };
    }
    let mut meshes: [Option<_>; 2 * CLOTHES.len() * POSES] = [None; 2 * CLOTHES.len() * POSES];
    for (k, slot) in meshes.iter_mut().enumerate() {
        let name = format!("resident_far:{k}");
        if !e.renderer.ent_meshes.contains_key(&name) {
            e.renderer.add_entity_mesh(&name, &mesh(k % 2 == 1, k / 2 % CLOTHES.len(), k / 2 / CLOTHES.len()));
        }
        *slot = e.renderer.ent_meshes.get(&name).copied();
    }
    // umbrellas over them when it rains
    const UMBRELLA: &str = "carry:umbrella:far";
    let falling = e.settings.rain;
    if falling > 0.0 && !e.renderer.ent_meshes.contains_key(UMBRELLA) {
        e.renderer.add_entity_mesh(UMBRELLA, &crate::carry::models::umbrella(0, false));
    }
    let canopy = e.renderer.ent_meshes.get(UMBRELLA).copied().filter(|_| falling > 0.0);
    // Thousands of them, on all the frame's threads. Who comes to ground whose height is not known yet follows after it.
    use rayon::prelude::*;
    let time = e.time;
    let st = &e.population;
    let reach2 = st.settings.far_m.powi(2) * 1.2;
    let (residents, bodies, places, stands, at) = (&st.residents, &st.bodies, &st.places, &st.street.stands, st.reach.at);
    let place = |i: &u32| {
        let r = residents.get(*i as usize)?;
        if !super::bodies::outside(r, now) || bodies.contains_key(&r.id) {
            return None;
        }
        let (p, dir, moving) = match (&r.trip, &r.walk) {
            (Some(t), Some(w)) => {
                let f = ((now - t.start) / (t.arrive - t.start).max(1e-9)).clamp(0.0, 1.0) as f32;
                let (p, d) = w.at(f * w.len());
                // (each on their own line of the pavement)
                let side = (quirk(r.id, 31) - 0.5) * 1.1;
                ([p[0] - d[1] * side, p[1] + d[0] * side], d, f < 1.0)
            }
            (Some(_), None) => return None,
            _ => {
                let yaw = stands.get(&r.id).map_or(quirk(r.id, 9) * 6.0, |s| s.yaw);
                (sim::position(r, places, now), [yaw.sin(), yaw.cos()], false)
            }
        };
        if d2(p, at) > reach2 {
            return None;
        }
        let cell = ((p[0] / CELL).round() as i32, (p[1] / CELL).round() as i32);
        Some((*i, p, dir, moving, cell))
    };
    let movers = &e.movers;
    let figure = |(i, p, dir, moving, _): &Placed, y: f32| {
        let r = &residents[*i as usize];
        let tall = r.looks.height_m / 1.75;
        // a stride of two steps is some 1.5 m
        let pose = if *moving { ((time * 0.95 * 4.0 + quirk(r.id, 21) as f64 * 4.0) as usize) % 4 } else { 4 };
        // (before the days of dyed cotton: brown, green and red wool)
        let old = places.get(r.home).and_then(|p| p.year).is_some_and(|y| y < 1900);
        let k = (quirk(r.id, 44) * CLOTHES.len() as f32) as usize % CLOTHES.len();
        let look = if old { [2, 4, 5][k % 3] } else { k };
        let mesh = meshes[(pose * CLOTHES.len() + look) * 2 + r.female as usize]?;
        let wp = site.to_body(DVec3::new(p[0] as f64, y as f64, p[1] as f64));
        let f = DVec3::new(dir[0] as f64, 0.0, dir[1] as f64).normalize_or(DVec3::Z);
        let turn = DMat3::from_cols(DVec3::Y.cross(f), DVec3::Y, f);
        let (ex, eu, ez) = site.axes_at(wp);
        let rot = (b2r * DMat3::from_cols(ex, eu, ez) * turn).as_mat3();
        let model = Mat4::from_translation((b2r * wp + center).as_vec3()) * Mat4::from_mat3(rot) * Mat4::from_scale(Vec3::splat(tall));
        let shade = 0.75 + 0.4 * quirk(r.id, 45);
        let d = EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [shade, shade, shade, 1.0], params: [0.0; 4], shade: [0.0; 4] } };
        let seen = moving.then(|| movers.see(crate::movers::Key::Resident(r.id), &d, b2r, center)).flatten();
        Some((d, seen))
    };
    let index = &st.cache.index;
    let shelter = |(i, _, _, _, _): &Placed, under: &EntityDraw| -> Option<EntityDraw> {
        use super::things;
        let r = &residents[*i as usize];
        let year = things::year_of(r, places);
        let lead = r.with.and_then(|l| residents.get(*index.get(&l)?));
        let now = things::Now { hour: 12.0, t: time, falling };
        if things::has(r, lead, year, &now, false) & crate::carry::Thing::Umbrella.bit() == 0 {
            return None;
        }
        // (in the hand of a figure 1.75 m tall)
        let model = Mat4::from_cols_array_2d(&under.gpu.model) * Mat4::from_translation(Vec3::new(-0.10, 1.22, 0.14));
        let c = crate::carry::tint(crate::carry::Thing::Umbrella, r.id);
        Some(EntityDraw { mesh: canopy?, gpu: EntGpu { model: model.to_cols_array_2d(), color: [c[0], c[1], c[2], 1.0], params: [0.0; 4], shade: [0.0; 4] } })
    };
    // (a figure, and what it holds)
    let show = |out: &mut Part, p: &Placed, y: f32| {
        let drawn = figure(p, y);
        if canopy.is_some() {
            let over = drawn.as_ref().and_then(|d| shelter(p, &d.0));
            out.ents.extend(over);
        }
        out.put(drawn);
    };
    let list = &st.figures[..st.figures.len().min(MOST)];
    const PART: usize = 128;
    let known = &heights.at;
    let some = |list: &[u32]| {
        let mut out = Part { ents: Vec::with_capacity(list.len()), ..Default::default() };
        for p in list.iter().filter_map(place) {
            match known.get(&p.4) {
                Some(y) => show(&mut out, &p, *y),
                None => out.want.push(p),
            }
        }
        out
    };
    let mut parts = crate::engine::frame_pool().install(|| list.par_chunks(PART).map(some).collect::<Vec<Part>>());
    // The heights nobody has looked up yet, each once. (Nobody waits too long for them: the rest come with the next frame.)
    let mut cells: Vec<(i32, i32)> = parts.iter().flat_map(|p| &p.want).map(|p| p.4).collect();
    if !cells.is_empty() {
        cells.sort_unstable();
        cells.dedup();
        cells.truncate(400);
        let surface = super::bodies::surface_fn(e);
        let height = |c: &(i32, i32)| (*c, surface([c.0 as f32 * CELL, c.1 as f32 * CELL]));
        // (a few are looked up sooner than other threads wake up)
        let made: Vec<_> = if cells.len() > 32 { crate::engine::frame_pool().install(|| cells.par_iter().with_min_len(8).map(height).collect()) } else { cells.iter().map(height).collect() };
        heights.at.extend(made);
        let mut late = Part::default();
        for p in parts.iter_mut().flat_map(|p| std::mem::take(&mut p.want)) {
            if let Some(y) = heights.at.get(&p.4) {
                show(&mut late, &p, *y);
            }
        }
        parts.push(late);
    }
    ents.reserve(parts.iter().map(|p| p.ents.len()).sum());
    for mut p in parts {
        ents.append(&mut p.ents);
        for seen in p.seen {
            e.movers.keep(seen);
        }
    }
    e.population.heights = heights;
    e.population.parts.note("figures", t0);
    e.perf.cpu("residents far", t0.elapsed().as_secs_f32() * 1000.0);
}
