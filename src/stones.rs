//! The loose stones, stumps and dead trunks that the plant generator lays on the ground (forest.rs), as shapes
//! that things run into: cars, loose bodies, falling trees and the player all ask [`near`].
//!
//! A stone's shape is the hull of what the shader draws for it: the archetype's mesh in the habit of the region's
//! rock ([`habit`], as `rock_shape` in veg.wgsl), turned, tilted and scaled like its instance. The shapes of a tile
//! are made when something first comes near and kept until the tile changes, so asking again costs next to nothing.
//! (Logs cut from felled trees can move: they are kept by treefall.rs.)

use crate::engine::Engine;
use crate::forest::{Instance, TileGeo, TileKey};
use crate::raytrace::{rand_u, veg_seed};
use crate::solids::{Hull, Kind, Solid};
use crate::treegen::{Archetype, ARCH_BOULDER, ARCH_DRYBOULDER, ARCH_DRYSTONE, ARCH_FALLEN, ARCH_FROSTBLOCK, ARCH_LOG, ARCH_ROCK, ARCH_STUMP, ARCH_WINDTHROW};
use glam::{DMat3, DVec3, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Friction of dry stone and dead wood against what slides over it.
pub const FRICTION: f64 = 0.7;
/// Stones smaller than this (their size times their scale, m) are stepped and driven over.
const SMALLEST: f32 = 0.3;
/// How far from its instance the longest of these things reaches, m: a windthrown trunk; a stone.
const FAR: [f64; 2] = [18.0, 2.5];
/// Tiles kept.
const KEEP: usize = 512;

/// One of them. `solid` is in the body frame.
#[derive(Clone, Debug)]
pub struct Stone {
    /// the same as long as it lies there
    pub id: u32,
    pub solid: Solid,
}

type Tile = ((u64, usize, usize), Arc<Vec<Stone>>);

/// The shapes made so far, by tile, and the corners of the archetypes' meshes.
#[derive(Default)]
pub struct Stones {
    tiles: Mutex<HashMap<TileKey, Tile>>,
    corners: std::sync::OnceLock<HashMap<u32, Vec<Vec3>>>,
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
    if kind > 3 || l < 1e-5 {
        return q;
    }
    let j = |a: u32, b: u32| rand_u(sid.wrapping_mul(a).wrapping_add(b));
    let j = Vec3::new(j(31, 1), j(37, 2), j(41, 3));
    let u = d / l;
    let mut k = 0.8;
    let (rr, half_h) = if kind == 3 {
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
            0 => (Vec3::new(0.80 + 0.18 * j.x, 0.60 + 0.12 * j.y, 0.68 + 0.15 * j.z), 2.2),
            1 => (Vec3::new(0.74 + 0.16 * j.x, 0.50 + 0.12 * j.y, 0.60 + 0.15 * j.z), 5.0),
            _ => {
                k = 0.85;
                (Vec3::new(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z), 4.0)
            }
        };
        let e = e * r;
        let a = (u.abs() / e + Vec3::splat(1e-6)).powf(pw);
        ((a.x + a.y + a.z).powf(-1.0 / pw), e.y)
    };
    Vec3::Y * (c + k * (0.46 * r - half_h)) + u * (l + (rr - l) * k)
}

/// The convex hull of the points farthest out along 26 directions: enough for a stone, and cheap to test.
fn hull_of(pts: &[DVec3]) -> Option<(Hull, DVec3)> {
    let mut far: Vec<DVec3> = vec![];
    for k in 0..27 {
        let d = DVec3::new((k % 3 - 1) as f64, (k / 3 % 3 - 1) as f64, (k / 9 - 1) as f64);
        if d == DVec3::ZERO {
            continue;
        }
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
            let kind = if arch == ARCH_FROSTBLOCK { 4 } else { pick(rock, sid) };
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
                    let m = archs.get(a as usize)?.lods.last()?;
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

    /// The stones of a tile (body frame), made now if they are not known.
    fn tile(&self, e: &Engine, key: TileKey) -> Option<Arc<Vec<Stone>>> {
        let loaded = e.forest.data.get(&key);
        // (the small stones come and go with the ground cover round the camera; the big ones are there for anybody)
        if loaded.is_none() && key.layer > 0 {
            return None;
        }
        let edits = e.forest.edits.get(&key);
        let changed = edits.map_or(0, |m| m.values().map(|x| 1 + x.adds.len() + x.replace.is_some() as usize).sum());
        let stamp = (e.forest.version, loaded.map_or(0, |d| Arc::as_ptr(d) as usize), changed);
        if let Some((s, t)) = self.tiles.lock().unwrap_or_else(|p| p.into_inner()).get(&key)
            && *s == stamp
        {
            return Some(t.clone());
        }
        let body = &e.cosmos.bodies[e.frame_body].data;
        let list = e.forest.tile_now(key, body, &e.body_stamps_of(e.frame_body));
        let geo: TileGeo = e.forest.geo_of(key);
        let corners = self.corners(&e.archetypes);
        let rock = body.rock_kind(crate::procgen::WPos::from_d(geo.origin.normalize() * body.radius));
        let mut out = vec![];
        for i in list.iter() {
            // (logs cut from a tree are kept, and may be pushed about, in treefall.rs)
            if i.arch() == ARCH_LOG && edits.is_some_and(|m| m.values().any(|x| x.adds.iter().any(|a| a.pos == i.pos && a.packed == i.packed))) {
                continue;
            }
            let id = veg_seed(i.pos, i.packed) << 2;
            for (k, s) in shapes(i, &e.archetypes, corners, rock).into_iter().enumerate() {
                out.push(Stone { id: id | k as u32, solid: s.placed(geo.origin, geo.frame) });
            }
        }
        let out = Arc::new(out);
        let mut tiles = self.tiles.lock().unwrap_or_else(|p| p.into_inner());
        if tiles.len() >= KEEP {
            tiles.clear();
        }
        tiles.insert(key, (stamp, out.clone()));
        Some(out)
    }
}

/// The stones, stumps and dead trunks within `r` metres of `at` (body frame) on the body the player is on, by the
/// balls that hold them. They are given in the body frame.
pub fn near(e: &Engine, at: DVec3, r: f64, mut f: impl FnMut(&Stone)) {
    let up = at.normalize_or_zero();
    if up == DVec3::ZERO || !e.cosmos.bodies[e.frame_body].data.biome.vegetation {
        return;
    }
    let a = up.any_orthonormal_vector();
    let b = up.cross(a);
    let mut keys: Vec<TileKey> = vec![];
    for (layer, far) in FAR.into_iter().enumerate() {
        let (_, _, arc) = e.forest.layer_grid(layer);
        let reach = r + far;
        // (tiles are up to a third smaller at the corners of a face)
        let n = (reach / (arc * 0.5)).ceil().max(1.0) as i64;
        let step = reach / n as f64;
        for i in -n..=n {
            for j in -n..=n {
                let k = e.forest.tile_at(layer, at + a * (i as f64 * step) + b * (j as f64 * step));
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
    }
    for k in keys {
        let Some(t) = e.stones.tile(e, k) else { continue };
        for s in t.iter().filter(|s| s.solid.center.distance_squared(at) < (s.solid.reach + r).powi(2)) {
            f(s);
        }
    }
}

/// [`near`] in the site frame, for a point in it.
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
            for kind in 0..4 {
                let mut rock = [0.0; 4];
                rock[kind] = 1.0;
                let i = Instance::tilted(Vec3::new(3.0 + kind as f32, 1.5, -7.0 + n as f32), arch, 0.17 * (kind + 1) as f32, 1.1, Vec2::new(0.3, -0.2));
                let s = shapes(&i, &archs, corners, rock);
                assert_eq!(s.len(), 1);
                let a = &archs[arch as usize];
                let sid = veg_seed(i.pos, i.packed);
                let k = if arch == ARCH_FROSTBLOCK { 4 } else { kind as u32 };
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
            "e = r * vec3f(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z); pw = 4.0; k = 0.85;",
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
