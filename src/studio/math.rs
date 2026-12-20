//! Pure geometry for the Studio: the editor camera (rays and projection), picking against entity boxes, box
//! selection, gizmo drags and snapping. Everything is in the site frame of the body in view (metres, +Y up,
//! x east, z south), in f64. No engine or GPU here, so all of it is unit-tested.

use glam::{DQuat, DVec3, EulerRot};

/// A pinhole camera in the site frame, as the renderer draws it (vertical field of view, square pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cam {
    pub eye: DVec3,
    /// Unit vectors: where it looks, to its right and its up (orthonormal).
    pub fwd: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    /// Vertical field of view in radians.
    pub fov_y: f64,
    /// Viewport size in pixels (the region the 3D view covers on screen).
    pub w: f64,
    pub h: f64,
    /// Top-left corner of the viewport on screen.
    pub x0: f64,
    pub y0: f64,
}

/// Points nearer than this to the eye plane are behind the camera for drawing.
pub const NEAR: f64 = 0.05;

impl Cam {
    /// A camera looking along `fwd` with `world_up` as the up hint.
    pub fn looking(eye: DVec3, fwd: DVec3, world_up: DVec3, fov_y: f64, w: f64, h: f64) -> Cam {
        let fwd = fwd.normalize();
        let mut right = fwd.cross(world_up);
        if right.length_squared() < 1e-12 {
            right = fwd.any_orthonormal_vector();
        }
        let right = right.normalize();
        let up = right.cross(fwd).normalize();
        Cam { eye, fwd, right, up, fov_y, w, h, x0: 0.0, y0: 0.0 }
    }

    fn tan_half(&self) -> f64 {
        (self.fov_y * 0.5).tan()
    }

    /// The ray through a screen pixel: (origin, unit direction).
    pub fn ray(&self, sx: f64, sy: f64) -> (DVec3, DVec3) {
        let t = self.tan_half();
        let aspect = self.w / self.h.max(1.0);
        let nx = ((sx - self.x0) / self.w.max(1.0)) * 2.0 - 1.0;
        let ny = 1.0 - ((sy - self.y0) / self.h.max(1.0)) * 2.0;
        let d = self.fwd + self.right * (nx * t * aspect) + self.up * (ny * t);
        (self.eye, d.normalize())
    }

    /// Camera-space depth of a point (distance along the view direction).
    pub fn depth(&self, p: DVec3) -> f64 {
        (p - self.eye).dot(self.fwd)
    }

    /// Screen position of a point, or None behind the camera.
    pub fn project(&self, p: DVec3) -> Option<[f64; 2]> {
        let r = p - self.eye;
        let z = r.dot(self.fwd);
        if z < NEAR {
            return None;
        }
        let t = self.tan_half();
        let aspect = self.w / self.h.max(1.0);
        let nx = r.dot(self.right) / (z * t * aspect);
        let ny = r.dot(self.up) / (z * t);
        Some([self.x0 + (nx + 1.0) * 0.5 * self.w, self.y0 + (1.0 - ny) * 0.5 * self.h])
    }

    /// A segment clipped to the near plane and projected; None when it is wholly behind the camera.
    pub fn project_segment(&self, a: DVec3, b: DVec3) -> Option<([f64; 2], [f64; 2])> {
        let (za, zb) = (self.depth(a), self.depth(b));
        if za < NEAR && zb < NEAR {
            return None;
        }
        let (mut a, mut b) = (a, b);
        if za < NEAR {
            a = b + (a - b) * ((zb - NEAR) / (zb - za));
        } else if zb < NEAR {
            b = a + (b - a) * ((za - NEAR) / (za - zb));
        }
        Some((self.project(a)?, self.project(b)?))
    }

    /// World size of one pixel at distance `d` (to keep gizmos a fixed size on screen).
    pub fn pixel_size_at(&self, d: f64) -> f64 {
        2.0 * d.max(NEAR) * self.tan_half() / self.h.max(1.0)
    }
}

/// An oriented box: centre, three unit axes and the half sizes along them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obb {
    pub center: DVec3,
    pub axes: [DVec3; 3],
    pub half: DVec3,
}

/// The rotation of an entity from its Euler angles in degrees (yaw about Y, pitch about X, roll about Z), as
/// `Entity::rotation_quat` does.
pub fn quat_from_euler_deg(r: [f64; 3]) -> DQuat {
    DQuat::from_euler(EulerRot::YXZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

/// Euler angles in degrees (yaw, pitch, roll) of a rotation, rounded to 1e-4 degree.
pub fn euler_deg_from_quat(q: DQuat) -> [f64; 3] {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    let r = |v: f64| (v.to_degrees() * 1e4).round() / 1e4;
    [r(y), r(x), r(z)]
}

impl Obb {
    /// The box of a mesh with local bounds `min..max`, placed at `pos` with rotation `rot_deg` and `scale`.
    pub fn from_entity(pos: DVec3, rot_deg: [f64; 3], scale: [f64; 3], min: DVec3, max: DVec3) -> Obb {
        let q = quat_from_euler_deg(rot_deg);
        let s = DVec3::from_array(scale);
        let c_local = (min + max) * 0.5 * s;
        let half = ((max - min) * 0.5 * s).abs().max(DVec3::splat(0.005));
        Obb { center: pos + q * c_local, axes: [q * DVec3::X, q * DVec3::Y, q * DVec3::Z], half }
    }

    pub fn corners(&self) -> [DVec3; 8] {
        let mut out = [DVec3::ZERO; 8];
        for (i, c) in out.iter_mut().enumerate() {
            let sx = if i & 1 == 0 { -1.0 } else { 1.0 };
            let sy = if i & 2 == 0 { -1.0 } else { 1.0 };
            let sz = if i & 4 == 0 { -1.0 } else { 1.0 };
            *c = self.center + self.axes[0] * (self.half.x * sx) + self.axes[1] * (self.half.y * sy) + self.axes[2] * (self.half.z * sz);
        }
        out
    }

    /// The 12 edges as index pairs into `corners()`.
    pub const EDGES: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

    /// Radius of the sphere around the box.
    pub fn radius(&self) -> f64 {
        self.half.length()
    }

    /// Distance along the ray to where it enters the box (0 if it starts inside), or None.
    pub fn ray_hit(&self, o: DVec3, d: DVec3) -> Option<f64> {
        let p = o - self.center;
        let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
        for i in 0..3 {
            let a = self.axes[i];
            let (e, f) = (a.dot(p), a.dot(d));
            let h = self.half[i];
            if f.abs() < 1e-12 {
                if e.abs() > h {
                    return None;
                }
                continue;
            }
            let (mut ta, mut tb) = ((-h - e) / f, (h - e) / f);
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            t0 = t0.max(ta);
            t1 = t1.min(tb);
            if t0 > t1 {
                return None;
            }
        }
        if t1 < 0.0 {
            return None;
        }
        Some(t0.max(0.0))
    }
}

/// The nearest box a ray hits: (id, distance). Boxes the ray starts inside count at distance 0 only when nothing
/// else is hit (so clicking from inside a large building still picks the furniture in front of you).
pub fn pick(o: DVec3, d: DVec3, items: &[(u32, Obb)], max_dist: f64) -> Option<(u32, f64)> {
    let mut best: Option<(u32, f64)> = None;
    let mut inside: Option<(u32, f64)> = None;
    for (id, b) in items {
        if let Some(t) = b.ray_hit(o, d) {
            if t > max_dist {
                continue;
            }
            if t == 0.0 {
                // prefer the smallest box we are inside
                let r = b.radius();
                if inside.is_none_or(|(_, br)| r < br) {
                    inside = Some((*id, r));
                }
            } else if best.is_none_or(|(_, bt)| t < bt) {
                best = Some((*id, t));
            }
        }
    }
    best.or(inside.map(|(id, _)| (id, 0.0)))
}

/// Ids whose box centre lies inside the screen rectangle (any two corners) and in front of the camera.
pub fn box_select(cam: &Cam, a: [f64; 2], b: [f64; 2], items: &[(u32, Obb)]) -> Vec<u32> {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    items
        .iter()
        .filter_map(|(id, o)| cam.project(o.center).filter(|p| p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1).map(|_| *id))
        .collect()
}

/// Round `v` to the nearest multiple of `step` (no snapping when step <= 0).
pub fn snap(v: f64, step: f64) -> f64 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// Parameter `t` along the line `p + a t` (a unit) of the point closest to the ray `o + d s` (d unit), or None
/// when they are nearly parallel.
pub fn closest_on_axis(o: DVec3, d: DVec3, p: DVec3, a: DVec3) -> Option<f64> {
    let w = p - o;
    let b = a.dot(d);
    let den = 1.0 - b * b;
    if den < 1e-6 {
        return None;
    }
    let (dw, aw) = (d.dot(w), a.dot(w));
    Some((b * dw - aw) / den)
}

/// Where a ray meets a plane (point `p0`, normal `n`), if in front of the ray.
pub fn ray_plane(o: DVec3, d: DVec3, p0: DVec3, n: DVec3) -> Option<DVec3> {
    let den = d.dot(n);
    if den.abs() < 1e-9 {
        return None;
    }
    let t = (p0 - o).dot(n) / den;
    (t >= 0.0).then(|| o + d * t)
}

/// Signed angle in radians from `from` to `to` about the axis `n` (both projected onto the plane of `n`).
pub fn signed_angle(from: DVec3, to: DVec3, n: DVec3) -> f64 {
    let a = from - n * from.dot(n);
    let b = to - n * to.dot(n);
    if a.length_squared() < 1e-18 || b.length_squared() < 1e-18 {
        return 0.0;
    }
    let (a, b) = (a.normalize(), b.normalize());
    a.cross(b).dot(n).atan2(a.dot(b))
}

/// Distance in pixels from a point to a screen segment.
pub fn dist_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
    let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
    let l2 = vx * vx + vy * vy;
    let t = if l2 < 1e-12 { 0.0 } else { ((wx * vx + wy * vy) / l2).clamp(0.0, 1.0) };
    let (dx, dy) = (wx - vx * t, wy - vy * t);
    (dx * dx + dy * dy).sqrt()
}

/// How far back to stand to see a sphere of `radius` whole with a vertical field of view `fov_y`.
pub fn frame_distance(radius: f64, fov_y: f64) -> f64 {
    (radius.max(0.25) / (fov_y * 0.5).sin().max(0.05)) * 1.1
}

/// The gizmo's tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GizmoMode {
    #[default]
    Translate,
    Rotate,
    Scale,
}

/// The axes a gizmo uses: the site frame's, or the (first) selected entity's own.
pub fn gizmo_axes(local: bool, rot_deg: [f64; 3]) -> [DVec3; 3] {
    if local {
        let q = quat_from_euler_deg(rot_deg);
        [q * DVec3::X, q * DVec3::Y, q * DVec3::Z]
    } else {
        [DVec3::X, DVec3::Y, DVec3::Z]
    }
}

/// A transform as the entity stores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xf {
    pub pos: DVec3,
    pub rot: [f64; 3],
    pub scale: [f64; 3],
}

/// Move by `t` metres along `axis` (snapped to `step` along the axis).
pub fn apply_translate(x: Xf, axis: DVec3, t: f64, step: f64) -> Xf {
    Xf { pos: x.pos + axis * snap(t, step), ..x }
}

/// Turn by `angle` radians about `axis` (world, or the entity's own when `local`), snapped to `step_deg`.
pub fn apply_rotate(x: Xf, axis_index: usize, local: bool, angle: f64, step_deg: f64) -> Xf {
    let a = snap(angle.to_degrees(), step_deg).to_radians();
    let q = quat_from_euler_deg(x.rot);
    let unit = [DVec3::X, DVec3::Y, DVec3::Z][axis_index.min(2)];
    let q2 = if local { q * DQuat::from_axis_angle(unit, a) } else { DQuat::from_axis_angle(unit, a) * q };
    Xf { rot: euler_deg_from_quat(q2), ..x }
}

/// Multiply the size along one of the entity's own axes (or all three with `axis_index` 3) by `factor`, the factor
/// snapped to `step` and the result kept above a millimetre.
pub fn apply_scale(x: Xf, axis_index: usize, factor: f64, step: f64) -> Xf {
    let f = if step > 0.0 { snap(factor, step).max(step) } else { factor.max(1e-3) };
    let mut s = x.scale;
    for (i, v) in s.iter_mut().enumerate() {
        if axis_index >= 3 || i == axis_index {
            *v = (*v * f).max(1e-3);
        }
    }
    Xf { scale: s, ..x }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Cam {
        Cam::looking(DVec3::new(0.0, 2.0, 10.0), DVec3::new(0.0, 0.0, -1.0), DVec3::Y, 60f64.to_radians(), 1280.0, 720.0)
    }

    #[test]
    fn project_and_ray_are_inverse() {
        let c = cam();
        let p = DVec3::new(1.5, 2.7, -3.0);
        let s = c.project(p).unwrap();
        let (o, d) = c.ray(s[0], s[1]);
        let t = (p - o).length();
        assert!((o + d * t - p).length() < 1e-9);
        // the centre of the screen looks straight ahead
        let (_, d) = c.ray(640.0, 360.0);
        assert!((d - c.fwd).length() < 1e-12);
        // behind the camera does not project
        assert!(c.project(DVec3::new(0.0, 2.0, 11.0)).is_none());
    }

    #[test]
    fn viewport_offset_is_respected() {
        let mut c = cam();
        c.x0 = 300.0;
        c.y0 = 40.0;
        let s = c.project(c.eye + c.fwd * 5.0).unwrap();
        assert!((s[0] - (300.0 + 640.0)).abs() < 1e-9 && (s[1] - (40.0 + 360.0)).abs() < 1e-9);
    }

    #[test]
    fn segment_is_clipped_at_the_near_plane() {
        let c = cam();
        let (a, b) = c.project_segment(DVec3::new(0.0, 0.0, 20.0), DVec3::new(0.0, 0.0, 0.0)).unwrap();
        assert!(a[1].is_finite() && b[1].is_finite());
        assert!(c.project_segment(DVec3::new(0.0, 0.0, 20.0), DVec3::new(1.0, 0.0, 30.0)).is_none());
    }

    #[test]
    fn ray_hits_rotated_box() {
        let b = Obb::from_entity(DVec3::new(0.0, 0.0, 0.0), [45.0, 0.0, 0.0], [2.0, 1.0, 1.0], DVec3::splat(-0.5), DVec3::splat(0.5));
        // along +X through the centre: the ray meets the rotated 2x1 box's long side, 0.5 / sin45 from the centre
        let t = b.ray_hit(DVec3::new(-10.0, 0.0, 0.0), DVec3::X).unwrap();
        let reach = 0.5 / 45f64.to_radians().sin();
        assert!((10.0 - t - reach).abs() < 1e-9, "t {t}");
        assert!(b.ray_hit(DVec3::new(-10.0, 2.0, 0.0), DVec3::X).is_none());
        assert!(b.ray_hit(DVec3::new(10.0, 0.0, 0.0), DVec3::X).is_none(), "box behind the ray");
        assert_eq!(b.ray_hit(DVec3::ZERO, DVec3::X), Some(0.0));
    }

    #[test]
    fn offset_bounds_move_the_centre() {
        // a tree: bounds from the ground up
        let b = Obb::from_entity(DVec3::new(5.0, 1.0, 0.0), [0.0; 3], [1.0, 2.0, 1.0], DVec3::new(-1.0, 0.0, -1.0), DVec3::new(1.0, 10.0, 1.0));
        assert!((b.center - DVec3::new(5.0, 11.0, 0.0)).length() < 1e-9);
        assert!((b.half - DVec3::new(1.0, 10.0, 1.0)).length() < 1e-9);
    }

    #[test]
    fn pick_takes_the_nearest_and_prefers_outside_hits() {
        let unit = |p: DVec3, s: f64| Obb::from_entity(p, [0.0; 3], [s; 3], DVec3::splat(-0.5), DVec3::splat(0.5));
        let items = vec![(1, unit(DVec3::new(0.0, 0.0, -10.0), 1.0)), (2, unit(DVec3::new(0.0, 0.0, -5.0), 1.0)), (3, unit(DVec3::ZERO, 100.0))];
        let (id, t) = pick(DVec3::ZERO, -DVec3::Z, &items, 1000.0).unwrap();
        assert_eq!(id, 2);
        assert!((t - 4.5).abs() < 1e-9);
        // only the big box we are inside: picked at 0
        assert_eq!(pick(DVec3::ZERO, DVec3::Z, &items, 1000.0), Some((3, 0.0)));
        assert_eq!(pick(DVec3::ZERO, -DVec3::Z, &items[..2], 4.0), None, "beyond max distance");
    }

    #[test]
    fn box_select_uses_projected_centres() {
        let c = cam();
        let unit = |p: DVec3| Obb::from_entity(p, [0.0; 3], [1.0; 3], DVec3::splat(-0.5), DVec3::splat(0.5));
        let items = vec![(1, unit(DVec3::new(0.0, 2.0, 0.0))), (2, unit(DVec3::new(30.0, 2.0, 0.0))), (3, unit(DVec3::new(0.0, 2.0, 20.0)))];
        let got = box_select(&c, [600.0, 300.0], [700.0, 420.0], &items);
        assert_eq!(got, vec![1]);
        let all = box_select(&c, [1280.0, 720.0], [0.0, 0.0], &items);
        // item 2 is off to the right of the screen, item 3 behind the camera
        assert_eq!(all, vec![1]);
    }

    #[test]
    fn axis_drag_follows_the_mouse_ray() {
        // a ray passing over the X axis at x = 3 gives t = 3
        let o = DVec3::new(3.0, 5.0, 5.0);
        let d = (DVec3::new(3.0, 0.0, 0.0) - o).normalize();
        let t = closest_on_axis(o, d, DVec3::ZERO, DVec3::X).unwrap();
        assert!((t - 3.0).abs() < 1e-9);
        assert!(closest_on_axis(o, DVec3::X, DVec3::ZERO, DVec3::X).is_none(), "parallel");
    }

    #[test]
    fn plane_and_angles() {
        let p = ray_plane(DVec3::new(0.0, 10.0, 0.0), -DVec3::Y, DVec3::ZERO, DVec3::Y).unwrap();
        assert!(p.length() < 1e-12);
        assert!(ray_plane(DVec3::new(0.0, 10.0, 0.0), DVec3::Y, DVec3::ZERO, DVec3::Y).is_none());
        let a = signed_angle(DVec3::X, DVec3::Z, DVec3::Y);
        assert!((a + std::f64::consts::FRAC_PI_2).abs() < 1e-12, "X to Z about +Y is -90 degrees (right-handed)");
    }

    #[test]
    fn snapping() {
        assert_eq!(snap(1.26, 0.25), 1.25);
        assert_eq!(snap(-0.13, 0.25), -0.25);
        assert_eq!(snap(1.26, 0.0), 1.26);
    }

    #[test]
    fn euler_round_trip() {
        for r in [[10.0, 20.0, 30.0], [-170.0, 45.0, 5.0], [0.0, 0.0, 0.0], [90.0, -30.0, 120.0]] {
            let q = quat_from_euler_deg(r);
            let back = quat_from_euler_deg(euler_deg_from_quat(q));
            assert!(q.dot(back).abs() > 1.0 - 1e-9, "{r:?}");
        }
        // matches the engine's own rotation (f32)
        let e = crate::scene::Entity { rotation: [30.0, 10.0, -20.0], ..Default::default() };
        let q = quat_from_euler_deg([30.0, 10.0, -20.0]);
        let qe = e.rotation_quat();
        let v = q * DVec3::X;
        let ve = qe * glam::Vec3::X;
        assert!((v.as_vec3() - ve).length() < 1e-5);
    }

    #[test]
    fn gizmo_transforms() {
        let x = Xf { pos: DVec3::new(1.0, 2.0, 3.0), rot: [0.0; 3], scale: [1.0, 2.0, 1.0] };
        let m = apply_translate(x, DVec3::X, 1.37, 0.5);
        assert!((m.pos - DVec3::new(2.5, 2.0, 3.0)).length() < 1e-12);
        let r = apply_rotate(x, 1, false, 33f64.to_radians(), 15.0);
        assert!((r.rot[0] - 30.0).abs() < 1e-6, "{:?}", r.rot);
        // local and world agree on a single yaw
        let r2 = apply_rotate(Xf { rot: [40.0, 0.0, 0.0], ..x }, 1, true, 20f64.to_radians(), 0.0);
        assert!((r2.rot[0] - 60.0).abs() < 1e-6);
        let s = apply_scale(x, 1, 1.5, 0.0);
        assert_eq!(s.scale, [1.0, 3.0, 1.0]);
        let s = apply_scale(x, 3, 2.0, 0.0);
        assert_eq!(s.scale, [2.0, 4.0, 2.0]);
        let s = apply_scale(x, 0, -5.0, 0.0);
        assert!(s.scale[0] > 0.0, "never zero or negative");
    }

    #[test]
    fn framing_and_pixel_size() {
        let fov = 60f64.to_radians();
        let d = frame_distance(5.0, fov);
        assert!(d > 10.0 && d < 12.0, "{d}");
        let c = cam();
        let px = c.pixel_size_at(10.0);
        // 720 pixels cover 2*10*tan(30deg)
        assert!((px * 720.0 - 20.0 * 30f64.to_radians().tan()).abs() < 1e-9);
        assert!(dist_to_segment([0.0, 1.0], [-1.0, 0.0], [1.0, 0.0]) - 1.0 < 1e-12);
        assert!((dist_to_segment([3.0, 0.0], [-1.0, 0.0], [1.0, 0.0]) - 2.0).abs() < 1e-12);
    }
}
