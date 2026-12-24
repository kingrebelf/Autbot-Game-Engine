//! Shadows of local lights (lamps, street lights, torches, fires: lights.rs). Lights with `shadows` on cast them, with
//! the `local_shadows` setting on.
//!
//! - **Rays** (GPUs with ray queries, `raytracing` on): every pixel keeps apart the shadow-casting lights that light
//!   it most, at most `local_shadow_lights` (lighting.wgsl `local_lights`), and traces one ray to a random point of
//!   each (rt.wgsl `rt_local_visibility`) through both acceleration structures: the ground, the entities and the
//!   plants with their leaves cut out. Nothing here: the CPU only passes the flags and the lights' sizes.
//! - **Shadow maps** (everywhere else): the nearest shadow-casting lights in view, at most `local_shadow_maps`, get
//!   maps in one depth texture array (`MAX_LIGHTS` lights x 6 layers of `RES` x `RES`): six cube faces for a point
//!   light, or one perspective map for a spot of up to `SPOT_MAX_DEG`. The entities in a light's reach and the near
//!   ground cast (`plan` picks them); plants do not. A light's maps are drawn again only when it moves, when an entity
//!   in its reach moves or changes, or every `REFRESH_FRAMES` frames, at most `FACES_PER_FRAME` faces a frame; a light
//!   whose maps are not all drawn yet is unshadowed. lighting.wgsl `local_shadow_map` reads them; the face of a
//!   direction and its axes are worked out there as `face_of` and `face_axes` do here.

use crate::renderer::LightGpu;
use glam::{Mat4, Vec3, Vec4};

/// Most lights with shadow maps.
pub const MAX_LIGHTS: usize = 8;
/// Side of a shadow map face, texels (lighting.wgsl LS_RES).
pub const RES: u32 = 512;
/// Near plane of the maps, metres (lighting.wgsl LS_NEAR): the bulb a light sits in does not shadow it.
pub const NEAR: f32 = 0.15;
/// Most faces drawn in one frame.
pub const FACES_PER_FRAME: usize = 12;
/// A light's maps are drawn again at least this often (animated meshes, edits of the ground).
pub const REFRESH_FRAMES: u64 = 60;
/// Spots up to this full cone angle take one map; wider ones six faces.
pub const SPOT_MAX_DEG: f32 = 150.0;

/// The axes of cube face `f` (+X, -X, +Y, -Y, +Z, -Z): forward, right, up (lighting.wgsl `ls_axes`).
pub fn face_axes(f: usize) -> [Vec3; 3] {
    match f {
        0 => [Vec3::X, Vec3::NEG_Z, Vec3::Y],
        1 => [Vec3::NEG_X, Vec3::Z, Vec3::Y],
        2 => [Vec3::Y, Vec3::X, Vec3::NEG_Z],
        3 => [Vec3::NEG_Y, Vec3::X, Vec3::Z],
        4 => [Vec3::Z, Vec3::X, Vec3::Y],
        _ => [Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y],
    }
}

/// The cube face a direction from the light falls in (lighting.wgsl `ls_face`).
pub fn face_of(d: Vec3) -> usize {
    let a = d.abs();
    if a.x >= a.y && a.x >= a.z {
        if d.x >= 0.0 { 0 } else { 1 }
    } else if a.y >= a.z {
        if d.y >= 0.0 { 2 } else { 3 }
    } else if d.z >= 0.0 {
        4
    } else {
        5
    }
}

/// A spot's one map: forward its direction, right and up made from it (lighting.wgsl `ls_spot_axes`).
pub fn spot_axes(fwd: Vec3) -> [Vec3; 3] {
    let up0 = if fwd.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let r = fwd.cross(up0).normalize();
    [fwd, r, r.cross(fwd)]
}

/// Tan of half the field of view of a spot's one map (its cone and a little more), or 0 for six cube faces.
pub fn spot_tan(l: &LightGpu) -> f32 {
    if l.color[3] < -1.5 {
        return 0.0;
    }
    let half = l.color[3].clamp(-1.0, 1.0).acos();
    if half * 2.0 > SPOT_MAX_DEG.to_radians() {
        return 0.0;
    }
    (half.tan() * 1.05).max(0.05)
}

/// The view-projection of one map: from the light at camera-relative `lp` along `axes` (forward, right, up), `tanh`
/// tan of half its field of view, depth 0 at `NEAR` to 1 at `range`. A point maps to x = right / (z tanh),
/// y = up / (z tanh), depth = A (z - NEAR) / z with z its distance along forward and A = range / (range - NEAR): what
/// lighting.wgsl `local_shadow_map` works out.
pub fn view_proj(lp: Vec3, axes: [Vec3; 3], tanh: f32, range: f32) -> Mat4 {
    let [f, r, u] = axes;
    let a = range / (range - NEAR).max(1e-3);
    let row = |v: Vec3, s: f32, k: f32| Vec4::new(v.x * s, v.y * s, v.z * s, -v.dot(lp) * s + k);
    Mat4::from_cols(row(r, 1.0 / tanh, 0.0), row(u, 1.0 / tanh, 0.0), row(f, a, -a * NEAR), row(f, 1.0, 0.0)).transpose()
}

/// The planes of one map's frustum (inside: dot(xyz, p) + w >= 0), for culling: the four sides and the near plane.
pub fn planes(lp: Vec3, axes: [Vec3; 3], tanh: f32) -> [Vec4; 5] {
    let [f, r, u] = axes;
    let pl = |n: Vec3| {
        let n = n.normalize();
        n.extend(-n.dot(lp))
    };
    [pl(f * tanh + r), pl(f * tanh - r), pl(f * tanh + u), pl(f * tanh - u), pl(f)]
}

/// Whether a sphere touches a frustum.
pub fn sphere_in(planes: &[Vec4], c: Vec3, r: f32) -> bool {
    !r.is_finite() || planes.iter().all(|p| p.truncate().dot(c) + p.w >= -r)
}

/// Which lights get shadow maps: those that cast shadows and whose reach touches the view (`view`: its planes, as
/// the culling's), in the order given (nearest first, as lights.rs `pick` sorts them), at most `max`.
pub fn pick(lights: &[LightGpu], view: &[Vec4], max: usize) -> Vec<usize> {
    lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.shadow[2] > 0.5 && l.color[0].max(l.color[1]).max(l.color[2]) > 0.0 && sphere_in(view, Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]), l.pos_range[3]))
        .map(|(i, _)| i)
        .take(max.min(MAX_LIGHTS))
        .collect()
}

/// What the renderer did this frame: `mode` off, rays or maps; lights with valid maps; faces drawn.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Stats {
    pub mode: &'static str,
    pub maps: u32,
    pub faces: u32,
}

/// One face to draw this frame.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// layer of the texture array (slot * 6 + face)
    pub layer: u32,
    /// the light (an index into the frame's lights)
    pub light: usize,
    pub view_proj: Mat4,
    pub planes: [Vec4; 5],
    /// whether the ground is drawn into it (not into a face looking up)
    pub ground: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    used: bool,
    /// the light's place (camera-relative + camera), reach, direction and map shape when it was drawn
    world: Vec3,
    range: f32,
    dir: Vec3,
    tanh: f32,
    /// what the casters in its reach were when it was drawn
    casters: u64,
    /// faces drawn since it became dirty (bit per face); all its maps valid
    done: u8,
    valid: bool,
    drawn_at: u64,
}

/// The slots of the shadow maps from frame to frame.
#[derive(Default)]
pub struct Planner {
    slots: [Slot; MAX_LIGHTS],
    frame: u64,
    /// faces drawn in total (for the stats)
    pub faces_drawn: u64,
}

/// A caster for `plan`: its centre (camera-relative) and bounding radius.
#[derive(Clone, Copy, Debug)]
pub struct Caster {
    pub center: Vec3,
    pub radius: f32,
}

impl Planner {
    /// This frame's plan: which lights have maps (their first layer written into `lights[i].shadow[0]`, -1 for the
    /// rest, and the map shape into `shadow[3]`) and the faces to draw. `cam`: the camera's position (in the render
    /// frame's axes), so a light standing still is known from frame to frame. `view`: the view's planes.
    /// `key`: the fingerprint of a caster's mesh and transform, asked for only where a chosen light reaches it (a city
    /// is ten thousand casters and more, and working them all out took 11 ms a frame).
    pub fn plan(&mut self, lights: &mut [LightGpu], view: &[Vec4], max: usize, cam: Vec3, casters: &[Caster], key: impl Fn(usize) -> u64) -> Vec<Face> {
        self.frame += 1;
        for l in lights.iter_mut() {
            l.shadow[0] = -1.0;
        }
        let chosen = pick(lights, view, max);
        let lp = |l: &LightGpu| Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]);
        let dir = |l: &LightGpu| Vec3::new(l.dir_inner[0], l.dir_inner[1], l.dir_inner[2]);
        // each chosen light keeps its slot if it had one
        let mut of: Vec<Option<usize>> = vec![None; chosen.len()];
        let mut taken = [false; MAX_LIGHTS];
        for (k, &i) in chosen.iter().enumerate() {
            let l = &lights[i];
            let w = lp(l) + cam;
            let tanh = spot_tan(l);
            let hit = (0..MAX_LIGHTS).find(|&s| {
                let sl = &self.slots[s];
                sl.used && !taken[s] && sl.world.distance(w) < 0.05 + 1e-5 * w.length() && (sl.range - l.pos_range[3]).abs() < 1e-3 && (sl.tanh - tanh).abs() < 1e-3 && (tanh == 0.0 || sl.dir.dot(dir(l)) > 0.9999)
            });
            if let Some(s) = hit {
                taken[s] = true;
                of[k] = Some(s);
            }
        }
        for s in 0..MAX_LIGHTS {
            if !taken[s] {
                self.slots[s].used = false;
            }
        }
        for (k, &i) in chosen.iter().enumerate() {
            if of[k].is_none() {
                let s = (0..MAX_LIGHTS).find(|&s| !self.slots[s].used).expect("a free slot");
                let l = &lights[i];
                self.slots[s] = Slot { used: true, world: lp(l) + cam, range: l.pos_range[3], dir: dir(l), tanh: spot_tan(l), casters: 0, done: 0, valid: false, drawn_at: 0 };
                of[k] = Some(s);
            }
        }
        // what casts into each light now: a change (or age) draws its maps again
        let mut faces = vec![];
        let mut order: Vec<(usize, usize)> = chosen.iter().zip(&of).map(|(&i, s)| (i, s.unwrap())).collect();
        // (lights without valid maps first, then the nearest)
        order.sort_by_key(|&(i, s)| (self.slots[s].valid, i));
        for &(i, s) in &order {
            let l = lights[i];
            let p = lp(&l);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for (k, c) in casters.iter().enumerate() {
                if c.center.distance(p) - c.radius.min(1e6) < l.pos_range[3] {
                    let q = ((c.center - p) * 100.0).round();
                    std::hash::Hash::hash(&[q.x as i64, q.y as i64, q.z as i64, key(k) as i64], &mut h);
                }
            }
            let casters_now = std::hash::Hasher::finish(&h);
            let sl = &mut self.slots[s];
            let faces_of = if sl.tanh > 0.0 { 1u8 } else { 6 };
            let all = ((1u16 << faces_of) - 1) as u8;
            if sl.casters != casters_now || (sl.valid && self.frame.saturating_sub(sl.drawn_at) >= REFRESH_FRAMES && sl.done == all) {
                sl.casters = casters_now;
                sl.done = 0;
            }
            for f in 0..faces_of as usize {
                if sl.done & (1 << f) != 0 || faces.len() >= FACES_PER_FRAME {
                    continue;
                }
                let axes = if sl.tanh > 0.0 { spot_axes(dir(&l)) } else { face_axes(f) };
                let tanh = if sl.tanh > 0.0 { sl.tanh } else { 1.0 };
                faces.push(Face { layer: (s * 6 + f) as u32, light: i, view_proj: view_proj(p, axes, tanh, l.pos_range[3]), planes: planes(p, axes, tanh), ground: axes[0].y < 0.7 });
                sl.done |= 1 << f;
            }
            if sl.done == all {
                if !sl.valid || faces.iter().any(|x| x.light == i) {
                    sl.drawn_at = self.frame;
                }
                sl.valid = true;
            }
        }
        for (k, &i) in chosen.iter().enumerate() {
            let s = of[k].unwrap();
            let sl = &self.slots[s];
            if sl.valid {
                lights[i].shadow[0] = (s * 6) as f32;
                lights[i].shadow[3] = sl.tanh;
            }
        }
        self.faces_drawn += faces.len() as u64;
        faces
    }

    /// Forget every map (the texture was made again, or the world moved under them).
    pub fn reset(&mut self) {
        self.slots = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(p: Vec3, range: f32, spot_cos: f32, shadows: bool) -> LightGpu {
        LightGpu { pos_range: [p.x, p.y, p.z, range], color: [1.0, 1.0, 1.0, spot_cos], dir_inner: [0.0, -1.0, 0.0, 1.0], shadow: [-1.0, 0.1, if shadows { 1.0 } else { 0.0 }, 0.0] }
    }

    /// What lighting.wgsl `local_shadow_map` works out for a point: face, uv in -1..1 and depth.
    fn shader_lookup(l: &LightGpu, rel: Vec3) -> (usize, Vec3) {
        let lp = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]);
        let p = rel - lp;
        let tanh = spot_tan(l);
        let (f, ax) = if tanh > 0.0 { (0, spot_axes(Vec3::from_slice(&l.dir_inner[..3]))) } else { (face_of(p), face_axes(face_of(p))) };
        let t = if tanh > 0.0 { tanh } else { 1.0 };
        let z = p.dot(ax[0]);
        let a = l.pos_range[3] / (l.pos_range[3] - NEAR);
        (f, Vec3::new(p.dot(ax[1]) / (z * t), p.dot(ax[2]) / (z * t), a * (z - NEAR) / z))
    }

    /// The matrices the faces are drawn with put every point where the shader looks for it, for cube faces and spots.
    #[test]
    fn faces_match_the_shader() {
        for f in 0..6 {
            let [a, b, c] = face_axes(f);
            assert!(a.dot(b).abs() + a.dot(c).abs() + b.dot(c).abs() < 1e-6, "face {f}: axes not orthogonal");
            assert_eq!(face_of(a), f);
        }
        let lp = Vec3::new(3.0, 6.0, -2.0);
        let spot = light(lp, 22.0, (60f32).to_radians().cos(), true);
        let point = light(lp, 12.0, -2.0, true);
        assert!(spot_tan(&spot) > 1.7 && spot_tan(&point) == 0.0);
        assert_eq!(spot_tan(&light(lp, 22.0, (80f32).to_radians().cos(), true)), 0.0, "160 degrees: six faces");
        let mut h = 7u32;
        let mut r = || {
            h ^= h << 13;
            h ^= h >> 17;
            h ^= h << 5;
            h as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        let mut n = 0;
        for _ in 0..2000 {
            let rel = lp + Vec3::new(r(), r(), r()) * 10.0;
            for l in [&spot, &point] {
                let (f, want) = shader_lookup(l, rel);
                if want.x.abs() > 1.0 || want.y.abs() > 1.0 || !(0.0..=1.0).contains(&want.z) || (rel - lp).length() < 0.5 {
                    continue;
                }
                let tanh = spot_tan(l);
                let axes = if tanh > 0.0 { spot_axes(Vec3::NEG_Y) } else { face_axes(f) };
                let c = view_proj(lp, axes, if tanh > 0.0 { tanh } else { 1.0 }, l.pos_range[3]) * rel.extend(1.0);
                let got = c.truncate() / c.w;
                assert!((got - want).length() < 1e-3, "{rel}: drawn at {got}, looked up at {want}");
                assert!(sphere_in(&planes(lp, axes, if tanh > 0.0 { tanh } else { 1.0 }), rel, 0.01));
                n += 1;
            }
        }
        assert!(n > 1000);
        // the near plane is depth 0, the range depth 1
        let vp = view_proj(lp, face_axes(3), 1.0, 12.0);
        let d = |z: f32| {
            let c = vp * (lp - Vec3::Y * z).extend(1.0);
            c.z / c.w
        };
        assert!(d(NEAR).abs() < 1e-5 && (d(12.0) - 1.0).abs() < 1e-5);
    }

    /// Only lights that cast shadows and reach into the view get maps, nearest first, at most the limit; a light keeps
    /// its slot while it stands still; its maps are drawn once, then again when a caster moves, within the budget.
    #[test]
    fn picking_and_redrawing() {
        // a view looking down -Z from the origin: its planes (left, right, bottom, top, near)
        let view = [Vec4::new(1.0, 0.0, -1.0, 0.0).normalize(), Vec4::new(-1.0, 0.0, -1.0, 0.0).normalize(), Vec4::new(0.0, 1.0, -1.0, 0.0).normalize(), Vec4::new(0.0, -1.0, -1.0, 0.0).normalize(), Vec4::new(0.0, 0.0, -1.0, -0.1)];
        let mut lights = vec![
            light(Vec3::new(0.0, 2.0, -5.0), 10.0, -2.0, false),  // no shadows
            light(Vec3::new(0.0, 2.0, 40.0), 10.0, -2.0, true),   // behind, out of reach of the view
            light(Vec3::new(1.0, 2.0, -8.0), 10.0, -2.0, true),   // point
            light(Vec3::new(-2.0, 6.0, -12.0), 20.0, 0.5, true), // street light (120 degrees)
            light(Vec3::new(3.0, 2.0, -30.0), 10.0, -2.0, true),
        ];
        assert_eq!(pick(&lights, &view, 8), vec![2, 3, 4]);
        assert_eq!(pick(&lights, &view, 2), vec![2, 3]);
        let mut p = Planner::default();
        let casters = [Caster { center: Vec3::new(1.0, 0.5, -9.0), radius: 0.8 }];
        // 6 + 1 faces fit in the first frame, the third light's 6 do not all fit (12 a frame)
        let f1 = p.plan(&mut lights, &view, 8, Vec3::ZERO, &casters, |_| 1);
        assert_eq!(f1.len(), FACES_PER_FRAME);
        assert!(lights[2].shadow[0] >= 0.0 && lights[3].shadow[0] >= 0.0 && lights[4].shadow[0] < 0.0, "a light with half its maps is unshadowed");
        assert!(lights[3].shadow[3] > 1.5, "the street light takes one wide map");
        assert!(f1.iter().filter(|f| f.light == 3).count() == 1 && f1.iter().all(|f| f.light != 0 && f.light != 1));
        assert!(f1.iter().filter(|f| f.light == 3).all(|f| f.ground));
        let f2 = p.plan(&mut lights, &view, 8, Vec3::ZERO, &casters, |_| 1);
        assert_eq!(f2.len(), 1, "the rest of the third light");
        assert!(lights[4].shadow[0] >= 0.0);
        // the camera moves; nothing else does: nothing to draw, the slots stay
        let slot = lights[2].shadow[0];
        let step = Vec3::new(0.3, 0.0, -0.4);
        let mut moved: Vec<LightGpu> = lights.iter().map(|l| LightGpu { pos_range: [l.pos_range[0] - step.x, l.pos_range[1] - step.y, l.pos_range[2] - step.z, l.pos_range[3]], ..*l }).collect();
        let cm = [Caster { center: casters[0].center - step, ..casters[0] }];
        assert!(p.plan(&mut moved, &view, 8, step, &cm, |_| 1).is_empty());
        assert_eq!(moved[2].shadow[0], slot);
        // a caster in the reach of the first light and the street light moves: their faces again (not the far light's)
        let cm2 = [Caster { center: cm[0].center + Vec3::X * 0.5, ..cm[0] }];
        let f3 = p.plan(&mut moved, &view, 8, step, &cm2, |_| 1);
        assert_eq!(f3.len(), 7);
        assert!(f3.iter().all(|f| f.light == 2 || f.light == 3));
        // after REFRESH_FRAMES they are drawn again anyway, within the budget
        let mut total = 0;
        for _ in 0..REFRESH_FRAMES + 2 {
            let n = p.plan(&mut moved, &view, 8, step, &cm2, |_| 1).len();
            assert!(n <= FACES_PER_FRAME);
            total += n;
        }
        assert!(total >= 13, "refreshed: {total} faces");
        // a light that goes gives its slot up
        moved.truncate(3);
        p.plan(&mut moved, &view, 8, step, &cm2, |_| 1);
        assert_eq!(p.slots.iter().filter(|s| s.used).count(), 1);
    }
}
