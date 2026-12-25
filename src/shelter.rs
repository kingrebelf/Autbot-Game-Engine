//! What stands over the camera while it rains or snows. The streaks and flakes are drawn over the finished picture
//! (postfx.wgsl), which knows how far away things are but not what is under a roof: without this it rains in every
//! room. A few times a second the triangles over the eye are looked up; when there are some, the roofed space round
//! the eye becomes a box (`DryBox`), and only what falls beyond that box is drawn, so rain is still seen through a
//! window or a hangar door.

use crate::engine::Engine;
use glam::{DMat3, DVec3, Vec2, Vec3};

/// How far from the eye a roof is followed (m). The farthest sheet of rain is drawn at 22 m.
const REACH: f32 = 60.0;
/// Triangles looked at in one go, nearest things first.
const MOST_TRIANGLES: usize = 250_000;

/// The roofed space round the eye, on the body the player is on: middle, axes and half sizes.
#[derive(Clone, Copy, Debug)]
pub struct DryBox {
    pub centre: DVec3,
    pub axes: DMat3,
    pub half: DVec3,
}

/// Outside every box: what the shaders get when nothing is overhead.
pub const OPEN: [[f32; 4]; 3] = [[0.0, 0.0, 0.0, 2.0]; 3];

impl DryBox {
    /// The rows that take a place relative to the camera into the box (-1 to 1 each way is inside).
    pub fn rows(&self, body_to_render: DMat3, body_centre: DVec3) -> [[f32; 4]; 3] {
        let c = body_to_render * self.centre + body_centre;
        std::array::from_fn(|k| {
            let r = body_to_render * self.axes.col(k) / self.half[k].max(0.01);
            [r.x as f32, r.y as f32, r.z as f32, -r.dot(c) as f32]
        })
    }
}

#[derive(Default)]
pub struct Shelter {
    pub dry: Option<DryBox>,
    looked: f64,
    at: Option<DVec3>,
}

/// Triangles over a level, seen from above.
#[derive(Default)]
struct Roofs {
    tris: Vec<[Vec2; 3]>,
}

impl Roofs {
    /// Add what of a mesh lies above `level`. `place` takes its vertices to the site frame.
    fn add(&mut self, verts: &[Vec3], idx: &[u32], level: f32) {
        for t in idx.chunks_exact(3) {
            let Some([a, b, c]) = [t[0], t[1], t[2]].map(|i| verts.get(i as usize).copied()).into_iter().collect::<Option<Vec<_>>>().and_then(|v| <[Vec3; 3]>::try_from(v).ok()) else { continue };
            if a.y.min(b.y).min(c.y) < level {
                continue;
            }
            let q = [a, b, c].map(|p| Vec2::new(p.x, p.z));
            // (walls are lines from above)
            if (q[1] - q[0]).perp_dot(q[2] - q[0]).abs() > 1e-4 {
                self.tris.push(q);
            }
        }
    }

    fn over(&self, p: Vec2) -> bool {
        self.tris.iter().any(|[a, b, c]| {
            let (x, y, z) = ((*b - *a).perp_dot(p - *a), (*c - *b).perp_dot(p - *b), (*a - *c).perp_dot(p - *c));
            (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
        })
    }

    /// How far the roof goes from `p` along `d` without a gap wider than a joint.
    fn extent(&self, p: Vec2, d: Vec2) -> f32 {
        let covered = |s: f32| self.over(p + d * s) || self.over(p + d * (s + 0.15));
        let mut far = 0.0;
        while far < REACH {
            let step = (far * 0.25).clamp(0.4, 2.0);
            if !covered(far + step) {
                let (mut lo, mut hi) = (far, far + step);
                for _ in 0..5 {
                    let m = 0.5 * (lo + hi);
                    if covered(m) { lo = m } else { hi = m }
                }
                return lo;
            }
            far += step;
        }
        REACH
    }
}

/// Look again at what is over the camera, if it is raining or snowing or there is fog to keep out.
pub fn update(e: &mut Engine, eye: DVec3) {
    if e.settings.rain <= 0.0 && e.settings.snow <= 0.0 && e.settings.fog_density < 0.0012 {
        e.shelter.dry = None;
        e.shelter.at = None;
        return;
    }
    // every second and a half standing still, five times a second on the move, at once after a jump
    let moved = e.shelter.at.map_or(f64::MAX, |a| a.distance(eye));
    let since = (e.time - e.shelter.looked).abs();
    if moved < 4.0 && since < if moved > 0.4 { 0.2 } else { 1.5 } {
        return;
    }
    e.shelter.looked = e.time;
    e.shelter.at = Some(eye);
    e.shelter.dry = look_up(e, eye);
}

fn look_up(e: &Engine, eye: DVec3) -> Option<DryBox> {
    let site = &e.sites[e.frame_body];
    let here = site.to_local(eye);
    let level = here.y as f32 + 0.1;
    let up_box = |c: DVec3, yaw: f64, half: DVec3| {
        let at = site.to_body(c);
        let (ex, up, ez) = site.axes_at(at);
        let (s, k) = yaw.sin_cos();
        DryBox { centre: at, axes: DMat3::from_cols(ex * k - ez * s, up, ex * s + ez * k), half }
    };
    // the ground itself overhead: a cave, a tunnel
    if e.ground(here.x as f32, here.z as f32) as f64 > here.y + 2.0 {
        return Some(up_box(here, 0.0, DVec3::splat(REACH as f64)));
    }
    let p = Vec2::new(here.x as f32, here.z as f32);
    let ctx = e.scripts.ctx.borrow();
    // things that reach over the eye, and near it: distance to their edge, the place, and the entity
    let mut near: Vec<(f32, DVec3, &crate::scene::Entity, crate::renderer::MeshRange)> = vec![];
    for x in &ctx.entities {
        if x.hidden || x.mesh.starts_with("tree:") {
            continue;
        }
        let Some(m) = e.renderer.ent_meshes.get(&x.mesh).copied().filter(|m| m.radius.is_finite()) else { continue };
        let r = m.radius * x.scale.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        let d = Vec2::new(x.position[0], x.position[2]).distance(p) - r;
        if d > REACH {
            continue;
        }
        let Some(at) = crate::audio::entity_pos(e, x) else { continue };
        if at.y as f32 + r > level {
            near.push((d, at, x, m));
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut roofs = Roofs::default();
    let mut left = MOST_TRIANGLES;
    let mut add = |roofs: &mut Roofs, (_, at, x, _): &(f32, DVec3, &crate::scene::Entity, crate::renderer::MeshRange)| {
        let Some((verts, idx)) = e.renderer.entity_mesh_data(&x.mesh) else { return };
        if idx.len() / 3 > left {
            return;
        }
        left -= idx.len() / 3;
        let (q, s, o) = (x.rotation_quat(), Vec3::from(x.scale), at.as_vec3());
        let placed: Vec<Vec3> = verts.iter().map(|v| o + q * (s * Vec3::from(v.pos))).collect();
        roofs.add(&placed, idx, level);
    };
    // what may be right overhead first: out in the open that is all there is to do
    let split = near.partition_point(|n| n.0 <= 0.0);
    let mut yaw = None;
    let mut widest = 0.0;
    for n in &near[..split] {
        let from = roofs.tris.len();
        add(&mut roofs, n);
        let own = Roofs { tris: roofs.tris[from..].to_vec() };
        if own.over(p) && n.3.radius * n.2.scale[0].abs() > widest {
            widest = n.3.radius * n.2.scale[0].abs();
            yaw = Some(n.2.rotation[0].to_radians());
        }
    }
    let yaw = yaw?;
    for n in &near[split..] {
        add(&mut roofs, n);
    }
    // (rotation of the entity about the vertical: its x axis is (cos, -sin) in x and z)
    let (s, c) = yaw.sin_cos();
    let (ax, az) = (Vec2::new(c, -s), Vec2::new(s, c));
    let [e0, w0, s0, n0] = [ax, -ax, az, -az].map(|d| roofs.extent(p, d));
    let mid = p + ax * (e0 - w0) * 0.5 + az * (s0 - n0) * 0.5;
    Some(up_box(DVec3::new(mid.x as f64, here.y, mid.y as f64), yaw as f64, DVec3::new((e0 + w0) as f64 * 0.5, 80.0, (s0 + n0) as f64 * 0.5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slab(x: [f32; 2], y: f32, z: [f32; 2]) -> (Vec<Vec3>, Vec<u32>) {
        (vec![Vec3::new(x[0], y, z[0]), Vec3::new(x[1], y, z[0]), Vec3::new(x[1], y, z[1]), Vec3::new(x[0], y, z[1])], vec![0, 1, 2, 0, 2, 3])
    }

    /// A roof of two slabs is followed over the joint and ends at its edges; a floor below the eye is no roof.
    #[test]
    fn roofs_are_followed_to_their_edges() {
        let mut r = Roofs::default();
        for (v, i) in [slab([-4.0, 5.0], 3.0, [-6.0, 6.0]), slab([5.05, 12.0], 3.2, [-6.0, 6.0]), slab([-50.0, 50.0], 0.0, [-50.0, 50.0])] {
            r.add(&v, &i, 1.7);
        }
        assert!(r.over(Vec2::ZERO) && !r.over(Vec2::new(-5.0, 0.0)));
        let far = |x: f32, z: f32| r.extent(Vec2::ZERO, Vec2::new(x, z));
        for (got, want) in [(far(1.0, 0.0), 12.0), (far(-1.0, 0.0), 4.0), (far(0.0, 1.0), 6.0), (far(0.0, -1.0), 6.0)] {
            assert!((got - want).abs() < 0.2, "{got} {want}");
        }
    }

    /// The rows put the camera and the walls where they are: inside within -1 to 1, the edge at 1.
    #[test]
    fn rows_measure_from_the_camera() {
        let b = DryBox { centre: DVec3::new(100.0, 5.0, 0.0), axes: DMat3::IDENTITY, half: DVec3::new(10.0, 80.0, 4.0) };
        let eye = DVec3::new(95.0, 5.0, 0.0);
        let m = b.rows(DMat3::IDENTITY, -eye);
        let at = |p: Vec3| m.map(|r| r[0] * p.x + r[1] * p.y + r[2] * p.z + r[3]);
        assert_eq!(at(Vec3::ZERO), [-0.5, 0.0, 0.0]);
        assert_eq!(at(Vec3::new(15.0, 0.0, 4.0)), [1.0, 0.0, 1.0]);
        assert!(OPEN[0][3].abs() > 1.0);
    }
}
