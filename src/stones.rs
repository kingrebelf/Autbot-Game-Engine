//! The loose stones, stumps and dead trunks that the plant generator lays on the ground (forest.rs), as shapes
//! that things run into: cars, loose bodies, falling trees and the player all ask [`near`].
//!
//! A stone's shape is the hull of what the shader draws for it: the archetype's mesh in the habit of the region's
//! rock ([`habit`], as `rock_shape` in veg.wgsl), turned, tilted and scaled like its instance. The shape of
//! each is made when something first comes near and kept until its tile changes, so asking again costs next to nothing.
//! (Logs cut from felled trees can move: they are kept by treefall.rs.)

use crate::engine::Engine;
use crate::forest::{Instance, TileGeo, TileKey};
use crate::raytrace::{rand_u, veg_seed};
use crate::solids::{Hull, Kind, Solid};
use crate::treegen::{Archetype, ARCH_BOULDER, ARCH_DRYBOULDER, ARCH_DRYSTONE, ARCH_FALLEN, ARCH_FROSTBLOCK, ARCH_LOG, ARCH_ROCK, ARCH_STUMP, ARCH_WINDTHROW};
use glam::{DMat3, DVec3, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Friction of dry stone and dead wood against what slides over it.
pub const FRICTION: f64 = 0.7;
/// Stones smaller than this (their size times their scale, m) are stepped and driven over.
const SMALLEST: f32 = 0.3;
/// How far from its instance the longest of these things reaches, m: a windthrown trunk; a stone.
pub const FAR: [f64; 2] = [18.0, 2.5];
/// Tiles kept.
const KEEP: usize = 512;

/// One of them. `solid` is in the body frame.
#[derive(Clone, Debug)]
pub struct Stone {
    /// the same as long as it lies there
    pub id: u32,
    pub solid: Solid,
}

/// One instance: about where it is (body frame), how far it reaches, and its shapes once something has come near.
struct Spot {
    at: DVec3,
    reach: f64,
    inst: Instance,
    made: OnceLock<Vec<Stone>>,
}

/// What lies on one tile.
struct Tile {
    geo: TileGeo,
    /// the rocks of the region (`BodyData::rock_kind`)
    rock: [f32; 4],
    spots: Vec<Spot>,
}

/// The shapes made so far, by tile, and the corners of the archetypes' meshes.
#[derive(Default)]
pub struct Stones {
    tiles: Mutex<HashMap<TileKey, ((u64, (usize, u64), usize), Arc<Tile>)>>,
    corners: OnceLock<HashMap<u32, Vec<Vec3>>>,
}

/// The rock a stone is a piece of (`rock_pick` in veg.wgsl): granite, limestone, sandstone, basalt, or 4 for none.
pub fn pick(w: [f32; 4], sid: u32) -> u32 {
    let w = w.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() / 255.0);
    let sum: f32 = w.iter().sum();
    if sum < 0.01 {
        return 4;
    }
    let mut r = rand_u(sid.wrapping_mul(29).wrapping_add(13)) * sum;
    for (k, w) in w.iter().take(3).enumerate() {
        if r < *w {
            return k as u32;
        }
        r -= w;
    }
    3
}

/// `rock_shape` in veg.wgsl: where the point `q` of a stone's mesh lies in the habit of its rock. `c`, `r`: the
/// mesh's centre height and bounding radius.
pub fn habit(q: Vec3, kind: u32, c: f32, r: f32, sid: u32) -> Vec3 {
    let d = q - Vec3::Y * c;
    let l = d.length();
    if kind > 3 && kind != 5 || l < 1e-5 {
        return q;
    }
    let j = |a: u32, b: u32| rand_u(sid.wrapping_mul(a).wrapping_add(b));
    let j = Vec3::new(j(31, 1), j(37, 2), j(41, 3));
    let u = d / l;
    let mut k = 0.8;
    let (rr, half_h) = if kind == 5 {
        // (worn by a river)
        let e = Vec3::new(0.74 + 0.14 * j.x, 0.46 + 0.12 * j.y, 0.62 + 0.14 * j.z) * r;
        let a = (u.abs() / e + Vec3::splat(1e-6)).powf(2.5);
        k = 0.92;
        ((a.x + a.y + a.z).powf(-1.0 / 2.5) * (0.97 + 0.07 * u.x * u.z + 0.06 * (3.1 * u.x + 6.0 * j.y).sin() * (2.7 * u.z + 2.0 * u.y + 6.0 * j.z).sin()), e.y)
    } else if kind == 3 {
        let a = r * (0.36 + 0.08 * j.y);
        let mut rr = r * (0.75 + 0.15 * j.x) / u.x.abs().max(1e-4);
        for f in 0..3 {
            let th = std::f32::consts::FRAC_PI_2 + f as f32 * std::f32::consts::FRAC_PI_3;
            rr = rr.min(a / (u.z * th.cos() + u.y * th.sin()).abs().max(1e-4));
        }
        k = 0.85;
        (rr, a)
    } else {
        let (e, pw) = match kind {
            0 => (Vec3::new(0.80 + 0.18 * j.x, 0.60 + 0.12 * j.y, 0.68 + 0.15 * j.z), 2.8),
            1 => (Vec3::new(0.74 + 0.16 * j.x, 0.50 + 0.12 * j.y, 0.60 + 0.15 * j.z), 5.0),
            _ => {
                (Vec3::new(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z), 4.0)
            }
        };
        let e = e * r;
        let a = (u.abs() / e + Vec3::splat(1e-6)).powf(pw);
        let mut rr = (a.x + a.y + a.z).powf(-1.0 / pw);
        // (the faces struck off it)
        for f in 0..7u32 {
            let fj = |a: u32, b: u32| rand_u(sid.wrapping_mul(a).wrapping_add(b));
            let fj = Vec3::new(fj(43, 5 * f + 7), fj(47, 7 * f + 11), fj(53, 3 * f + 13));
            let (sin, cos) = ((f as f32 + 0.8 * fj.x) * 2.3999632).sin_cos();
            let fy = -0.15 + 1.1 * fj.y;
            let flat = (1.0 - fy * fy).sqrt();
            let nf = Vec3::new(cos * flat, fy, sin * flat);
            let reach = u.dot(nf);
            if reach > 0.05 {
                rr = rr.min((e * nf).length() * (0.70 + 0.26 * fj.z) / reach);
            }
        }
        k = 0.88;
        (rr, e.y)
    };
    Vec3::Y * (c + k * (0.46 * r - half_h)) + u * (l + (rr - l) * k)
}

/// The convex hull of the points farthest out along 40 directions: enough for a stone, and cheap to test.
fn hull_of(pts: &[DVec3]) -> Option<(Hull, DVec3)> {
    let mut far: Vec<DVec3> = vec![];
    for k in 0..40 {
        // (evenly over the ball, along a spiral)
        let y = 1.0 - (k as f64 + 0.5) / 20.0;
        let (sin, cos) = (k as f64 * 2.399963229728653).sin_cos();
        let r = (1.0 - y * y).sqrt();
        let d = DVec3::new(cos * r, y, sin * r);
        let p = pts.iter().copied().max_by(|a, b| a.dot(d).total_cmp(&b.dot(d)))?;
        if !far.iter().any(|q| q.distance_squared(p) < 1e-6) {
            far.push(p);
        }
    }
    let p = crate::breakables::fracture::Poly::hull(&far)?;
    let mid = p.verts.iter().copied().sum::<DVec3>() / p.verts.len() as f64;
    let tris = p.faces.iter().map(|(_, f)| [f[0], f[1], f[2]]).collect();
    Some((Hull::new(p.verts.iter().map(|v| *v - mid).collect(), tris)?, mid))
}

/// How far from its place an instance reaches (at most), m; None for anything that is not a stone, a stump or dead
/// wood, or too small to matter.
fn reach_of(inst: &Instance, archs: &[Archetype]) -> Option<f64> {
    let a = archs.get(inst.arch() as usize)?;
    let s = inst.scale() as f64;
    match inst.arch() {
        ARCH_ROCK | ARCH_DRYSTONE | ARCH_BOULDER | ARCH_DRYBOULDER | ARCH_FROSTBLOCK => (a.species.height * inst.scale() >= SMALLEST).then_some((a.bound_radius * 1.1 + a.bound_center_y.abs()) as f64 * s),
        ARCH_STUMP => Some(a.species.height as f64 * s + 0.5),
        ARCH_LOG => Some(3.6 * s),
        ARCH_FALLEN => Some(11.5 * s),
        ARCH_WINDTHROW => Some(13.5 * s),
        _ => None,
    }
}

/// The shapes of one instance, in its tile's frame. Empty for anything that is not a stone, a stump or dead wood.
pub fn shapes(inst: &Instance, archs: &[Archetype], corners: &HashMap<u32, Vec<Vec3>>, rock: [f32; 4]) -> Vec<Solid> {
    let (arch, scale) = (inst.arch(), inst.scale());
    let Some(a) = archs.get(arch as usize) else { return vec![] };
    let (at, s) = (Vec3::from(inst.pos).as_dvec3(), scale as f64);
    // turned about the vertical, then laid on the slope (tilt_rot in veg.wgsl)
    let (sin, cos) = (inst.yaw() as f64).sin_cos();
    let turn = DMat3::from_cols(DVec3::new(cos, 0.0, sin), DVec3::Y, DVec3::new(-sin, 0.0, cos));
    let t = inst.tilt();
    let lay = DMat3::from_quat(glam::DQuat::from_rotation_arc(DVec3::Y, DVec3::new(t.x as f64, 1.0, t.y as f64).normalize())) * turn;
    // a round trunk along the instance's x axis, from x0 to x1 at height y
    let trunk = |x0: f64, x1: f64, y: f64, r: f64| {
        let axes = DMat3::from_cols(lay.y_axis, lay.x_axis, -lay.z_axis);
        Solid::new(Kind::Cylinder, at + lay * DVec3::new((x0 + x1) * 0.5, y, 0.0) * s, axes, DVec3::new(r, (x1 - x0) * 0.5, r) * s)
    };
    let r = a.species.trunk_radius as f64;
    match arch {
        ARCH_ROCK | ARCH_DRYSTONE | ARCH_BOULDER | ARCH_DRYBOULDER | ARCH_FROSTBLOCK => {
            let Some(pts) = corners.get(&arch).filter(|_| a.species.height * scale >= SMALLEST) else { return vec![] };
            let sid = veg_seed(inst.pos, inst.packed);
            let kind = if arch == ARCH_FROSTBLOCK { 4 } else if arch == ARCH_ROCK && inst.is_worn() { 5 } else { pick(rock, sid) };
            let pts: Vec<DVec3> = pts.iter().map(|p| habit(*p, kind, a.bound_center_y, a.bound_radius, sid).as_dvec3() * s).collect();
            let Some((hull, mid)) = hull_of(&pts) else { return vec![] };
            let half = hull.verts.iter().fold(DVec3::ZERO, |a, v| a.max(v.abs()));
            vec![Solid::new(Kind::Hull(Arc::new(hull)), at + lay * mid, lay, half)]
        }
        ARCH_STUMP => {
            let (lo, hi) = (-0.5, a.species.height as f64);
            vec![Solid::new(Kind::Cylinder, at + DVec3::Y * ((lo + hi) * 0.5 * s), DMat3::IDENTITY, DVec3::new(r, (hi - lo) * 0.5, r) * s)]
        }
        ARCH_LOG => vec![trunk(-3.25, 3.25, r * 0.62, r * 0.9)],
        // (they taper: two lengths each, and the upturned roots of a windthrown tree)
        ARCH_FALLEN => vec![trunk(0.0, 5.5, r * 0.8, r * 0.85), trunk(5.5, 11.0, r * 0.5, r * 0.5)],
        ARCH_WINDTHROW => vec![trunk(0.3, 6.5, r * 0.85, r * 0.85), trunk(6.5, 13.0, r * 0.5, r * 0.5), trunk(0.0, 0.4, r, 1.2)],
        _ => vec![],
    }
}

impl Stones {
    fn corners(&self, archs: &[Archetype]) -> &HashMap<u32, Vec<Vec3>> {
        self.corners.get_or_init(|| {
            [ARCH_ROCK, ARCH_DRYSTONE, ARCH_BOULDER, ARCH_DRYBOULDER, ARCH_FROSTBLOCK]
                .into_iter()
                .filter_map(|a| {
                    // (the finest: the far ones of a pile of frost-split blocks leave some of it out)
                    let m = archs.get(a as usize)?.lods.first()?;
                    let mut pts: Vec<Vec3> = vec![];
                    for v in &m.vertices {
                        let p = Vec3::from(v.pos);
                        if !pts.iter().any(|q| q.distance_squared(p) < 1e-6) {
                            pts.push(p);
                        }
                    }
                    Some((a, pts))
                })
                .collect()
        })
    }

    /// What lies on a tile, looked up now if it is not known.
    fn tile(&self, e: &Engine, key: TileKey) -> Option<Arc<Tile>> {
        let loaded = e.forest.data.get(&key);
        // (the small stones come and go with the ground cover round the camera; the big ones are there for anybody)
        if loaded.is_none() && key.layer > 0 {
            return None;
        }
        let edits = e.forest.edits.get(&key);
        let changed = edits.map_or(0, |m| m.values().map(|x| 1 + x.adds.len() + x.replace.is_some() as usize).sum());
        // (a tile that is not loaded, or is being grown again after a terrain edit, answers for one state of the ground)
        let grown = loaded.filter(|_| !e.forest.is_stale(key)).map_or_else(|| (0, e.body_stamps_of(e.frame_body).generation()), |d| (Arc::as_ptr(d) as usize, 0));
        let stamp = (e.forest.version, grown, changed);
        if let Some((s, t)) = self.tiles.lock().unwrap_or_else(|p| p.into_inner()).get(&key)
            && *s == stamp
        {
            return Some(t.clone());
        }
        let body = &e.cosmos.bodies[e.frame_body].data;
        if !e.forest.tile_soon(key, body, &e.body_stamps_of(e.frame_body)) {
            return None;
        }
        let list = e.forest.tile_now(key, body, &e.body_stamps_of(e.frame_body));
        let geo: TileGeo = e.forest.geo_of(key);
        // (logs cut from a tree are kept, and may be pushed about, in treefall.rs)
        let cut = |i: &Instance| i.arch() == ARCH_LOG && edits.is_some_and(|m| m.values().any(|x| x.adds.iter().any(|a| a.pos == i.pos && a.packed == i.packed)));
        let spots = list
            .iter()
            .filter_map(|i| {
                let reach = reach_of(i, &e.archetypes).filter(|_| !cut(i))?;
                Some(Spot { at: geo.origin + geo.frame * Vec3::from(i.pos).as_dvec3(), reach, inst: *i, made: OnceLock::new() })
            })
            .collect();
        let rock = body.rock_at(crate::procgen::WPos::from_d(geo.origin.normalize() * body.radius), geo.origin.normalize().as_vec3());
        let out = Arc::new(Tile { geo, rock, spots });
        let mut tiles = self.tiles.lock().unwrap_or_else(|p| p.into_inner());
        if tiles.len() >= KEEP {
            tiles.clear();
        }
        tiles.insert(key, (stamp, out.clone()));
        Some(out)
    }

    /// The shapes of one of them (body frame), made the first time something comes near.
    fn made<'a>(&self, e: &Engine, t: &Tile, s: &'a Spot) -> &'a [Stone] {
        s.made.get_or_init(|| {
            let id = veg_seed(s.inst.pos, s.inst.packed) << 2;
            let list = shapes(&s.inst, &e.archetypes, self.corners(&e.archetypes), t.rock);
            list.into_iter().enumerate().map(|(k, x)| Stone { id: id | k as u32, solid: x.placed(t.geo.origin, t.geo.frame) }).collect()
        })
    }
}

/// The stones, stumps and dead trunks within `r` metres along the ground of `at` (body frame, on the body the
/// player is on), by the balls that hold them. They are given in the body frame.
pub fn near(e: &Engine, at: DVec3, r: f64, mut f: impl FnMut(&Stone)) {
    let up = at.normalize_or_zero();
    if up == DVec3::ZERO || !e.cosmos.bodies[e.frame_body].data.biome.vegetation {
        return;
    }
    let flat = |p: DVec3| {
        let d = p - at;
        (d - up * d.dot(up)).length_squared()
    };
    for (layer, far) in FAR.into_iter().enumerate() {
        for k in e.forest.tiles_near(layer, at, r + far) {
            let Some(t) = e.stones.tile(e, k) else { continue };
            for s in t.spots.iter().filter(|s| flat(s.at) < (s.reach + r).powi(2)) {
                e.stones.made(e, &t, s).iter().filter(|s| flat(s.solid.center) < (s.solid.reach + r).powi(2)).for_each(&mut f);
            }
        }
    }
}

/// [`near`] in the site frame, for a point in it. (What lies on land that is not known yet comes a few frames later.)
pub fn near_site(e: &Engine, at: DVec3, r: f64) -> Vec<Stone> {
    let site = &e.sites[e.frame_body];
    let mut out = vec![];
    near(e, site.to_body(at), r, |s| {
        let (ex, eu, ez) = site.axes_at(s.solid.center);
        let axes = DMat3::from_cols(ex, eu, ez).transpose() * s.solid.axes;
        out.push(Stone { id: s.id, solid: Solid { center: site.to_local(s.solid.center), axes, ..s.solid.clone() } });
    });
    out
}

/// A granite boulder on level ground at `at`, for the tests of what runs into it.
#[cfg(test)]
pub fn test_boulder(at: DVec3, scale: f32) -> Stone {
    let archs = crate::treegen::build_archetypes();
    let st = Stones::default();
    let i = Instance::new(Vec3::ZERO, ARCH_BOULDER, 0.2, scale);
    let s = shapes(&i, &archs, st.corners(&archs), [1.0, 0.0, 0.0, 0.0]).remove(0);
    Stone { id: 7, solid: s.placed(at, DMat3::IDENTITY) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    /// What the vertex shader does to a point of the mesh.
    fn drawn(p: Vec3, i: &Instance) -> DVec3 {
        let (l, (sn, cs), t) = (p * i.scale(), i.yaw().sin_cos(), i.tilt());
        let r = Vec3::new(l.x * cs - l.z * sn, l.y, l.x * sn + l.z * cs);
        let g = Vec3::new(t.x, 1.0, t.y).normalize();
        let k = 1.0 / (1.0 + g.y);
        let v = Vec3::new(
            r.x * (1.0 - g.x * g.x * k) + r.y * g.x - r.z * g.x * g.z * k,
            -r.x * g.x + r.y * g.y - r.z * g.z,
            -r.x * g.x * g.z * k + r.y * g.z + r.z * (1.0 - g.z * g.z * k),
        );
        (v + Vec3::from(i.pos)).as_dvec3()
    }

    #[test]
    fn a_stone_is_as_big_as_it_is_drawn() {
        let archs = crate::treegen::build_archetypes();
        let st = Stones::default();
        let corners = st.corners(&archs);
        for (n, arch) in [ARCH_ROCK, ARCH_BOULDER, ARCH_DRYSTONE, ARCH_DRYBOULDER, ARCH_FROSTBLOCK].into_iter().enumerate() {
            for kind in 0..if arch == ARCH_ROCK { 5 } else { 4 } {
                let mut rock = [0.0; 4];
                rock[kind % 4] = 1.0;
                let mut i = Instance::tilted(Vec3::new(3.0 + kind as f32, 1.5, -7.0 + n as f32), arch, 0.17 * (kind + 1) as f32, 1.1, Vec2::new(0.3, -0.2));
                if kind == 4 {
                    i = i.worn();
                }
                let s = shapes(&i, &archs, corners, rock);
                assert_eq!(s.len(), 1);
                assert!((s[0].center - Vec3::from(i.pos).as_dvec3()).length() + s[0].reach <= reach_of(&i, &archs).unwrap() * 1.05);
                let a = &archs[arch as usize];
                let sid = veg_seed(i.pos, i.packed);
                let k = if arch == ARCH_FROSTBLOCK { 4 } else if kind == 4 { 5 } else { kind as u32 };
                let size = a.bound_radius as f64 * i.scale() as f64;
                let mut worst = (0.0f64, 0.0f64);
                for v in &a.lods[0].vertices {
                    let d = s[0].dist(drawn(habit(Vec3::from(v.pos), k, a.bound_center_y, a.bound_radius, sid), &i)).0;
                    worst = (worst.0.max(d), worst.1.min(d));
                }
                // nothing drawn stands far out of the shape, and the shape is not far bigger than the drawing
                assert!(worst.0 < 0.2 * size, "archetype {arch} of rock {kind}: {:.2} m out of {size:.2}", worst.0);
                assert!(worst.1 > -0.5 * size, "archetype {arch} of rock {kind}: {:.2} m inside {size:.2}", worst.1);
            }
        }
    }

    /// `habit` is `rock_shape` of the shader.
    #[test]
    fn stones_have_the_shape_the_shader_gives_them() {
        let wgsl = include_str!("../shaders/veg.wgsl");
        for s in [
            "var e = r * vec3f(0.80 + 0.18 * j.x, 0.60 + 0.12 * j.y, 0.68 + 0.15 * j.z);",
            "e = r * vec3f(0.74 + 0.16 * j.x, 0.50 + 0.12 * j.y, 0.60 + 0.15 * j.z); pw = 5.0;",
            "e = r * vec3f(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z); pw = 4.0;",
            "vec3f(rand_u(sid * 43u + 5u * f + 7u), rand_u(sid * 47u + 7u * f + 11u), rand_u(sid * 53u + 3u * f + 13u))",
            "let th = (f32(f) + 0.8 * fj.x) * 2.3999632;",
            "let fy = -0.15 + 1.1 * fj.y;",
            "let t = length(e * nf) * (0.70 + 0.26 * fj.z) / reach;",
            "k = 0.88;",
            "let e = r * vec3f(0.74 + 0.14 * j.x, 0.46 + 0.12 * j.y, 0.62 + 0.14 * j.z);",
            "rr = pow(a.x + a.y + a.z, -1.0 / 2.5) * (0.97 + 0.07 * u.x * u.z + 0.06 * sin(3.1 * u.x + 6.0 * j.y) * sin(2.7 * u.z + 2.0 * u.y + 6.0 * j.z));",
            "k = 0.92;",
            "let a = r * (0.36 + 0.08 * j.y);",
            "let hl = r * (0.75 + 0.15 * j.x);",
            "vec3f(rand_u(sid * 31u + 1u), rand_u(sid * 37u + 2u), rand_u(sid * 41u + 3u))",
            "let lift = k * (0.46 * r - half_h);",
            "rand_u(sid * 29u + 13u) * sum",
        ] {
            assert!(wgsl.contains(s), "veg.wgsl no longer has {s}: change stones.rs with it");
        }
    }

    #[test]
    fn dead_wood_lies_where_it_is_drawn() {
        let archs = crate::treegen::build_archetypes();
        let none = HashMap::new();
        for arch in [ARCH_LOG, ARCH_FALLEN, ARCH_WINDTHROW] {
            let i = Instance::tilted(Vec3::new(4.0, 2.0, 9.0), arch, 0.3, 1.0, Vec2::new(0.2, 0.1));
            let s = shapes(&i, &archs, &none, [0.0; 4]);
            // points along the middle of the drawn trunk are inside, and three trunks to the side are not
            for x in [1.0f32, 3.0] {
                let r = archs[arch as usize].species.trunk_radius;
                let d = |p: Vec3| s.iter().map(|s| s.dist(drawn(p, &i)).0).fold(f64::MAX, f64::min);
                assert!(d(Vec3::new(x, r * 0.7, 0.0)) < 0.0, "archetype {arch} at {x}");
                assert!(d(Vec3::new(x, r * 0.7, r * 3.0)) > 0.0 && d(Vec3::new(x, r * 3.0, 0.0)) > 0.0, "archetype {arch} at {x}");
            }
        }
        // a pebble is no obstacle, a bush neither
        assert!(shapes(&Instance::new(Vec3::ZERO, ARCH_ROCK, 0.0, 0.4), &archs, &none, [1.0, 0.0, 0.0, 0.0]).is_empty());
        assert!(shapes(&Instance::new(Vec3::ZERO, crate::treegen::ARCH_LEAFLITTER, 0.0, 1.0), &archs, &none, [1.0, 0.0, 0.0, 0.0]).is_empty());
    }
}
