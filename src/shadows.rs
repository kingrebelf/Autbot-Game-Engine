//! Shadow cascade fitting and update scheduling.
//!
//! Cascades are spheres centred on the camera: the shaders pick a cascade by
//! radial distance, so a sphere of radius `split` covers every receiver of that
//! cascade whichever way the camera looks. That is tighter than a sphere
//! around the frustum slice (more texels per metre, fewer casters) and makes a
//! rendered cascade reusable for several frames: far cascades are re-rendered
//! only every few frames and re-expressed relative to the moving camera in
//! between. Nothing here assumes a flat world; everything is camera-relative.

use glam::{Mat4, Vec3, Vec4};

#[derive(Clone, Copy)]
struct Cached {
    vp: Mat4, // relative to `eye`
    eye: Vec3,
    look: Look,
    sun: Vec3,
    radius: f32,
    res: u32,
    frame: u64,
    valid: bool,
}

/// Which way the camera looks and how wide: what a cascade's casters were chosen for.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub dir: Vec3,
    pub up: Vec3,
    /// projection scales x, y
    pub zoom: [f32; 2],
}

impl Look {
    /// True when a camera looking this way sees nothing outside `was`'s view widened by `TURN` on every side.
    fn within(&self, was: &Look) -> bool {
        let cos = TURN.to_radians().cos();
        // (a turn is about one axis: the angle between the looks and the roll about them each have to be small)
        self.zoom == was.zoom && self.dir.dot(was.dir) >= cos.max(0.0) && self.dir.dot(was.dir).min(1.0).acos() + self.up.dot(was.up).clamp(-1.0, 1.0).acos() <= TURN.to_radians()
    }
}

/// Degrees the camera may turn before a cascade kept from an earlier frame is drawn again: its casters are those whose
/// shadow the camera could see at the time, give or take this much.
pub const TURN: f32 = 8.0;

/// Leaves out shadow casters whose shadow nobody can see. A caster matters to a cascade only when its bounding sphere,
/// swept from the caster away from the sun down to the lowest ground around, touches the view (widened by `TURN`, and by
/// how far the camera may move, for the cascades that are kept for several frames); and when that sweep is not wholly
/// inside the next smaller cascade, whose map is the one read there. Used for entities on the CPU and, through
/// `CullParams`, for plants on the GPU (`shadow_matters` in cull_shared.wgsl: the same test).
#[derive(Clone, Copy)]
pub struct CasterCull {
    pub on: bool,
    /// The camera's frustum planes, camera-relative (the far plane is not used).
    pub planes: [Vec4; 5],
    pub sun: Vec3,
    /// Per cascade: height of the lowest ground in it (camera-relative), how far off its shadows are looked up, sine of the turn, metres of movement.
    pub reach: [[f32; 4]; 4],
    /// Per cascade: radius inside which the smaller cascades are read (0 = none), and the lowest ground in there.
    pub inner: [[f32; 2]; 4],
}

impl CasterCull {
    pub const OFF: CasterCull = CasterCull { on: false, planes: [Vec4::ZERO; 5], sun: Vec3::Y, reach: [[0.0; 4]; 4], inner: [[0.0; 2]; 4] };

    /// `ground`: camera-relative (nearest distance, lowest height) of every piece of ground near the camera.
    pub fn new(planes: &[Vec4; 6], sun: Vec3, splits: &[f32; 5], interval: [u32; 4], ground: &[(f32, f32)]) -> Self {
        let lowest = |r: f32| ground.iter().filter(|g| g.0 <= r).map(|g| g.1).fold(f32::MAX, f32::min);
        let mut out = CasterCull { on: sun.y > 0.01 && !ground.is_empty(), planes: std::array::from_fn(|i| planes[i]), sun, reach: [[0.0; 4]; 4], inner: [[0.0; 2]; 4] };
        for c in 0..4 {
            let kept = interval[c].max(1) > 1;
            let moved = if kept { splits[c + 1] * PAD } else { 0.0 };
            out.reach[c] = [lowest(splits[c + 1] * 1.1), splits[c + 1] * 1.07 + moved, if kept { TURN.to_radians().sin() } else { 0.0 }, moved];
            if c > 0 {
                // (the shaders dither the change of cascade over 6 % of the distance; 2 m for the search for blockers)
                let r = splits[c] * 0.94 - moved - 2.0;
                out.inner[c] = [r.max(0.0), lowest(splits[c])];
            }
        }
        out
    }

    /// Whether the sphere at `at` (camera-relative) can cast a shadow that is seen and is read from cascade `c`.
    pub fn matters(&self, c: usize, at: Vec3, r: f32) -> bool {
        if !self.on {
            return true;
        }
        let [low, far, sin_turn, moved] = self.reach[c];
        let sweep = |low: f32| ((at.y + r - low) / self.sun.y).max(0.0);
        // the part of the sweep that is near enough for the cascade to be read there
        let along = at.dot(self.sun);
        let (t0, t1) = ((along - far - r).max(0.0), sweep(low).min(along + far + r));
        if t1 < t0 {
            return false;
        }
        let (a, b) = (at - self.sun * t0, at - self.sun * t1);
        let (la, lb) = (a.length() * sin_turn, b.length() * sin_turn);
        for p in &self.planes {
            let n = p.truncate();
            if (n.dot(a) + la).max(n.dot(b) + lb) + p.w < -(r + moved) {
                return false;
            }
        }
        let [inner, low] = self.inner[c];
        let b = at - self.sun * sweep(low);
        !(at.length().max(b.length()) + r < inner)
    }
}

pub struct ShadowPlan {
    /// Light matrices relative to the current eye.
    pub vp: [Mat4; 4],
    /// Which cascades must be drawn this frame.
    pub render: [bool; 4],
    /// World size of one shadow texel per cascade (metres).
    pub texel: [f32; 4],
}

pub struct ShadowScheduler {
    cache: [Cached; 4],
    frame: u64,
}

/// Extra radius so a cached cascade still covers its receivers after the camera moved.
pub const PAD: f32 = 0.06;
const BACK: f32 = 2500.0;

fn fit(sun_dir: Vec3, radius: f32, res: u32, world_origin_rel: Vec3) -> Mat4 {
    let up = if sun_dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let light_view = glam::camera::rh::view::look_at_mat4(sun_dir * (radius + BACK), Vec3::ZERO, up);
    let proj = glam::camera::rh::proj::directx::orthographic(-radius, radius, -radius, radius, 0.0, 2.0 * radius + BACK + 500.0);
    // texel snapping to stop shimmering (in light space)
    let vp = proj * light_view;
    let origin = vp.project_point3(world_origin_rel);
    let texel = 2.0 / res as f32;
    let fix = Mat4::from_translation(Vec3::new((origin.x / texel).round() * texel - origin.x, (origin.y / texel).round() * texel - origin.y, 0.0));
    fix * vp
}

impl ShadowScheduler {
    pub fn new() -> Self {
        let c = Cached { vp: Mat4::IDENTITY, eye: Vec3::ZERO, look: Look { dir: Vec3::NEG_Z, up: Vec3::Y, zoom: [1.0; 2] }, sun: Vec3::Y, radius: 0.0, res: 0, frame: 0, valid: false };
        ShadowScheduler { cache: [c; 4], frame: 0 }
    }

    /// Forget everything (shadow texture re-created, world changed under a still camera, ...).
    pub fn invalidate(&mut self) {
        for c in &mut self.cache {
            c.valid = false;
        }
    }

    /// `splits[c + 1]` is the radial end of cascade `c`. `interval[c]` = render
    /// cascade `c` every n-th frame (1 = always). `force` renders all cascades.
    pub fn plan(&mut self, eye: Vec3, look: Look, sun_dir: Vec3, splits: &[f32; 5], res: u32, interval: [u32; 4], force: bool) -> ShadowPlan {
        self.frame += 1;
        let mut out = ShadowPlan { vp: [Mat4::IDENTITY; 4], render: [true; 4], texel: [0.0; 4] };
        for c in 0..4 {
            let n = interval[c].max(1) as u64;
            // a cascade that may be reused needs slack for camera motion
            let radius = splits[c + 1] * if n > 1 { 1.0 + PAD } else { 1.0 };
            let k = &self.cache[c];
            // the second and third cascade take turns, and the far one goes with the third, which costs less than the second
            let due = n == 1 || self.frame % n == [0, 1, 0, 2][c] % n || self.frame - k.frame >= n;
            let stale = !k.valid
                || k.res != res
                || (k.radius - radius).abs() > 1e-3
                || k.eye.distance(eye) > splits[c + 1] * PAD
                || !look.within(&k.look)
                || k.sun.dot(sun_dir) < 0.999_999; // ~0.08 degrees
            if force || due || stale {
                let vp = fit(sun_dir, radius, res, -eye);
                self.cache[c] = Cached { vp, eye, look, sun: sun_dir, radius, res, frame: self.frame, valid: true };
                out.vp[c] = vp;
            } else {
                // rel_then = rel_now + (eye_now - eye_then)
                out.vp[c] = k.vp * Mat4::from_translation(eye - k.eye);
                out.render[c] = false;
            }
            out.texel[c] = 2.0 * radius / res as f32;
        }
        out
    }
}

/// Sort shadow casters so that each cascade can draw a prefix of the list.
///
/// `spheres[i]` is the camera-relative bounding sphere (xyz, radius) of
/// `items[i]`; `planes[c]` are cascade `c`'s culling planes. The cascades are
/// nested boxes around the camera, so a caster inside cascade `c` is also
/// inside every larger one. Returns, per cascade, how many leading items to draw.
pub fn sort_casters<T: Copy>(items: &mut Vec<T>, spheres: &[Vec4], planes: &[[Vec4; 6]; 4]) -> [u32; 4] {
    let mut keyed: Vec<(u8, T)> = items
        .iter()
        .zip(spheres)
        .map(|(it, s)| {
            let first = (0..4).find(|&c| planes[c].iter().all(|p| p.truncate().dot(s.truncate()) + p.w >= -s.w)).unwrap_or(4);
            (first as u8, *it)
        })
        .collect();
    keyed.retain(|k| k.0 < 4);
    keyed.sort_by_key(|k| k.0);
    let mut counts = [0u32; 4];
    for k in &keyed {
        for c in k.0 as usize..4 {
            counts[c] += 1;
        }
    }
    items.clear();
    items.extend(keyed.into_iter().map(|k| k.1));
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Look = Look { dir: Vec3::NEG_Z, up: Vec3::Y, zoom: [1.0; 2] };

    #[test]
    fn far_cascades_are_throttled_and_follow_the_camera() {
        let mut s = ShadowScheduler::new();
        let splits = [0.1, 25.0, 80.0, 220.0, 700.0];
        let sun = Vec3::new(0.3, 0.8, 0.2).normalize();
        let first = s.plan(Vec3::ZERO, LOOK, sun, &splits, 2048, [1, 2, 2, 4], false);
        assert_eq!(first.render, [true; 4]);
        let mut renders = [0; 4];
        let mut with_second = 0;
        for i in 1..=40 {
            let eye = Vec3::new(i as f32 * 0.4, 0.0, 0.0); // 24 m/s at 60 fps
            let p = s.plan(eye, LOOK, sun, &splits, 2048, [1, 2, 2, 4], false);
            // (after the first round, in which every cascade finds its turn)
            with_second += (i > 4 && p.render[1] && p.render[3]) as u32;
            for c in 0..4 {
                renders[c] += p.render[c] as u32;
                // a world point must land on the same shadow texel whether the cascade was reused or not
                if !p.render[c] {
                    let k = s.cache[c];
                    let world = Vec3::new(10.0, 2.0, -30.0);
                    let a = p.vp[c].project_point3(world - eye);
                    let b = k.vp.project_point3(world - k.eye);
                    assert!((a - b).length() < 1e-4, "cascade {c}: {a} vs {b}");
                }
            }
        }
        assert_eq!(renders[0], 40);
        assert_eq!(with_second, 0, "the far cascade is not drawn in the second one's frames");
        assert!(renders[1] <= 21 && renders[2] <= 21 && renders[3] <= 11, "{renders:?}");
        // a jump further than the slack forces a re-render of everything
        let p = s.plan(Vec3::new(5000.0, 0.0, 0.0), LOOK, sun, &splits, 2048, [1, 2, 2, 4], false);
        assert_eq!(p.render, [true; 4]);
    }

    #[test]
    fn a_turn_redraws_the_kept_cascades() {
        let mut s = ShadowScheduler::new();
        let splits = [0.1, 25.0, 80.0, 220.0, 700.0];
        let sun = Vec3::new(0.3, 0.8, 0.2).normalize();
        let turned = |deg: f32| Look { dir: glam::Quat::from_rotation_y(deg.to_radians()) * Vec3::NEG_Z, ..LOOK };
        // (past the frames on which each cascade's turn comes round)
        for _ in 0..5 {
            s.plan(Vec3::ZERO, LOOK, sun, &splits, 2048, [1, 1000, 1000, 1000], false);
        }
        assert_eq!(s.plan(Vec3::ZERO, turned(TURN * 0.9), sun, &splits, 2048, [1, 1000, 1000, 1000], false).render, [true, false, false, false]);
        assert_eq!(s.plan(Vec3::ZERO, turned(TURN * 1.1), sun, &splits, 2048, [1, 1000, 1000, 1000], false).render, [true; 4]);
        // and the zoom (field of view)
        assert_eq!(s.plan(Vec3::ZERO, Look { zoom: [0.5; 2], ..turned(TURN * 1.1) }, sun, &splits, 2048, [1, 1000, 1000, 1000], false).render, [true; 4]);
    }

    /// No caster whose shadow falls on a point the camera sees (now, or after turning and moving as far as a kept
    /// cascade allows) may be left out of the cascade that point reads.
    #[test]
    fn no_seen_shadow_loses_its_caster() {
        let splits = [0.1, 25.0, 80.0, 220.0, 700.0];
        let rnd = |i: u32, k: u32| crate::noise::hashf(i as i32, k as i32, 7);
        let proj = glam::camera::rh::proj::directx::perspective_infinite_reverse(70f32.to_radians(), 16.0 / 9.0, 0.1);
        let (mut kept, mut left_out) = (0, 0);
        for i in 0..200_000u32 {
            let sun = Vec3::new(rnd(i, 1) - 0.5, 0.05 + rnd(i, 2), rnd(i, 3) - 0.5).normalize();
            let look = |yaw: f32, pitch: f32| {
                let (y, p) = (yaw.to_radians(), pitch.to_radians());
                Vec3::new(y.sin() * p.cos(), p.sin(), -y.cos() * p.cos())
            };
            let (yaw, pitch) = (rnd(i, 4) * 360.0, rnd(i, 5) * 60.0 - 30.0);
            let view = |d: Vec3| glam::camera::rh::view::look_to_mat4(Vec3::ZERO, d, Vec3::Y);
            let vp = proj * view(look(yaw, pitch));
            let planes = crate::renderer::frustum_planes(&vp, false, true);
            // flat ground 10 m under the camera, a little relief above it
            let cull = CasterCull::new(&planes, sun, &splits, [1, 2, 2, 4], &[(0.0, -10.0)]);
            // a point on the ground, seen from where the camera stands some frames later
            let c = (i % 4) as usize;
            let far = splits[c] + (splits[c + 1] - splits[c]) * rnd(i, 6);
            let a = rnd(i, 7) * std::f32::consts::TAU;
            let kept_c = c > 0;
            let moved = if kept_c { Vec3::new(rnd(i, 8) - 0.5, 0.0, rnd(i, 9) - 0.5).normalize() * splits[c + 1] * PAD * 0.99 } else { Vec3::ZERO };
            let (dy, dp) = if kept_c { ((rnd(i, 10) - 0.5) * TURN, (rnd(i, 11) - 0.5) * TURN) } else { (0.0, 0.0) };
            let from_eye = Vec3::new(a.sin() * far, -10.0 + 5.0 * rnd(i, 12), -a.cos() * far);
            if from_eye.length() < splits[c] || from_eye.length() > splits[c + 1] {
                continue;
            }
            let clip = proj * view(look(yaw + dy, pitch + dp)) * from_eye.extend(1.0);
            if clip.w <= 0.0 || clip.x.abs() > clip.w || clip.y.abs() > clip.w {
                continue;
            }
            // something up the ray to the sun from it, in the cascade's own frame
            let point = from_eye + moved;
            let caster = point + sun * rnd(i, 13) * 60.0;
            assert!(cull.matters(c, caster, 0.5), "cascade {c}: caster {caster} shades {point}, sun {sun}");
            kept += 1;
            // and what stands behind the camera with its shadow going further back is not drawn
            left_out += !cull.matters(c, -look(yaw, 0.0) * splits[c + 1] * 0.9, 0.5) as u32;
        }
        assert!(kept > 5000 && left_out > kept / 3, "{kept} {left_out}");
    }

    #[test]
    fn casters_are_sorted_into_nested_prefixes() {
        let boxp = |r: f32| [Vec4::new(1.0, 0.0, 0.0, r), Vec4::new(-1.0, 0.0, 0.0, r), Vec4::new(0.0, 1.0, 0.0, r), Vec4::new(0.0, -1.0, 0.0, r), Vec4::new(0.0, 0.0, 1.0, r), Vec4::new(0.0, 0.0, -1.0, r)];
        let planes = [boxp(10.0), boxp(30.0), boxp(100.0), boxp(300.0)];
        let mut items = vec![0u32, 1, 2, 3, 4];
        let spheres = [Vec4::new(250.0, 0.0, 0.0, 1.0), Vec4::new(5.0, 0.0, 0.0, 1.0), Vec4::new(1000.0, 0.0, 0.0, 1.0), Vec4::new(50.0, 0.0, 0.0, 1.0), Vec4::new(20.0, 0.0, 0.0, 1.0)];
        let counts = sort_casters(&mut items, &spheres, &planes);
        assert_eq!(items, vec![1, 4, 3, 0]);
        assert_eq!(counts, [1, 2, 3, 4]);
    }
}
