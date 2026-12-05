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
    sun: Vec3,
    radius: f32,
    res: u32,
    frame: u64,
    valid: bool,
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
const PAD: f32 = 0.06;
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
        let c = Cached { vp: Mat4::IDENTITY, eye: Vec3::ZERO, sun: Vec3::Y, radius: 0.0, res: 0, frame: 0, valid: false };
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
    pub fn plan(&mut self, eye: Vec3, sun_dir: Vec3, splits: &[f32; 5], res: u32, interval: [u32; 4], force: bool) -> ShadowPlan {
        self.frame += 1;
        let mut out = ShadowPlan { vp: [Mat4::IDENTITY; 4], render: [true; 4], texel: [0.0; 4] };
        for c in 0..4 {
            let n = interval[c].max(1) as u64;
            // a cascade that may be reused needs slack for camera motion
            let radius = splits[c + 1] * if n > 1 { 1.0 + PAD } else { 1.0 };
            let k = &self.cache[c];
            // phase by cascade index so throttled cascades land on different frames
            let due = n == 1 || self.frame % n == c as u64 % n || self.frame - k.frame >= n;
            let stale = !k.valid
                || k.res != res
                || (k.radius - radius).abs() > 1e-3
                || k.eye.distance(eye) > splits[c + 1] * PAD
                || k.sun.dot(sun_dir) < 0.999_999; // ~0.08 degrees
            if force || due || stale {
                let vp = fit(sun_dir, radius, res, -eye);
                self.cache[c] = Cached { vp, eye, sun: sun_dir, radius, res, frame: self.frame, valid: true };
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

    #[test]
    fn far_cascades_are_throttled_and_follow_the_camera() {
        let mut s = ShadowScheduler::new();
        let splits = [0.1, 25.0, 80.0, 220.0, 700.0];
        let sun = Vec3::new(0.3, 0.8, 0.2).normalize();
        let first = s.plan(Vec3::ZERO, sun, &splits, 2048, [1, 2, 2, 4], false);
        assert_eq!(first.render, [true; 4]);
        let mut renders = [0; 4];
        for i in 1..=40 {
            let eye = Vec3::new(i as f32 * 0.4, 0.0, 0.0); // 24 m/s at 60 fps
            let p = s.plan(eye, sun, &splits, 2048, [1, 2, 2, 4], false);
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
        assert!(renders[1] <= 21 && renders[2] <= 21 && renders[3] <= 11, "{renders:?}");
        // a jump further than the slack forces a re-render of everything
        let p = s.plan(Vec3::new(5000.0, 0.0, 0.0), sun, &splits, 2048, [1, 2, 2, 4], false);
        assert_eq!(p.render, [true; 4]);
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
