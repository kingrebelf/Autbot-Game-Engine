//! Light inside rooms. A furnished room carries a small description of itself (`RoomLight`, on the entity that holds
//! its lamps): its box, where its lamps and windows are, the colours of its floor, walls and ceiling and the boxes
//! its furniture fills. lighting.wgsl (`room_find`, `room_light`, `room_mirror`) lights whatever stands in the box from
//! it: every lamp as a glowing area, every window as a patch of sky and ground, the light that bounces between the
//! surfaces, the shade under and beside furniture and in corners, and windows and lamps mirrored in polished floors.
//!
//! The nearest `MAX_ROOMS` rooms do this. They travel in the lights buffer (lights.rs): a room's header is a light
//! that shines nothing, placed before the real ones so that the clusters sort it too; what the header points at lies
//! after the last light, where no loop comes by. A room further off falls back to its plain point light.

use crate::renderer::LightGpu;
use glam::{DMat3, DVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Rooms lit this way in one frame, how far off they may be (m), and the light slots their descriptions may take.
pub const MAX_ROOMS: usize = 64;
pub const REACH: f32 = 90.0;
pub const MAX_SLOTS: usize = 1200;
pub const MAX_LAMPS: usize = 12;
pub const MAX_WINDOWS: usize = 8;
pub const MAX_BOXES: usize = 32;
/// Numbers before the lamps in a room's description (vec4s): two whole slots. Lamps, windows and boxes each begin a slot
/// of their own, so the shader reads slot by slot.
const HEAD: usize = 8;

/// Everything in metres, from the middle of the room: x and z along its walls, y up.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct RoomLight {
    /// the middle of the room from the entity's
    pub centre: [f32; 3],
    /// half its size
    pub half: [f32; 3],
    /// what the lamps give off together for each 1 of the light's `brightness`: light times square metres (a floor in
    /// noon sun gets 3 per square metre)
    pub flux: f32,
    /// how much of that goes every way, not just down (0 a flat panel .. 1 a bare bulb); -1: spots on rails, turned to
    /// the walls. A lamp whose half size is under 4 cm is a bulb in a shade.
    pub round: f32,
    /// light of open fires, which shine by themselves: here only what the walls throw back of it (as `flux`, for a
    /// brightness of 1)
    #[serde(skip_serializing_if = "is_zero")]
    pub fire: f32,
    /// where the fire is, x and z
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire_at: Option<[f32; 2]>,
    /// x, y, z, share of the flux, half width, half depth
    pub lamps: Vec<[f32; 6]>,
    /// side (0 = -z, 1 = +x, 2 = +z, 3 = -x), middle along it, middle's height, half width, half height
    pub windows: Vec<[f32; 5]>,
    /// what stands on the floor: x, z, height, half width, half depth
    pub boxes: Vec<[f32; 5]>,
    /// floor, walls, ceiling (linear)
    pub colors: [[f32; 3]; 3],
    /// open to its neighbours: its light runs into theirs
    pub open: bool,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// The light of a wood fire, as far as the eye does not take its warmth for white.
const FIRE: [f32; 3] = [1.24, 0.96, 0.74];

impl RoomLight {
    pub fn check(&self) -> Result<(), String> {
        if self.lamps.len() > MAX_LAMPS || self.windows.len() > MAX_WINDOWS || self.boxes.len() > MAX_BOXES {
            return Err(format!("room light: at most {MAX_LAMPS} lamps, {MAX_WINDOWS} windows and {MAX_BOXES} boxes"));
        }
        let all = self.centre.iter().chain(&self.half).chain([&self.flux, &self.round, &self.fire]).chain(self.fire_at.iter().flatten()).chain(self.lamps.iter().flatten()).chain(self.windows.iter().flatten()).chain(self.boxes.iter().flatten()).chain(self.colors.iter().flatten());
        if all.into_iter().any(|v| !v.is_finite()) || self.half.iter().any(|h| *h <= 0.0) || self.flux < 0.0 || self.fire < 0.0 {
            return Err("room light: numbers must be finite, the room must have a size".into());
        }
        Ok(())
    }

    /// Lamps by bays when there are more than the shader takes: (x, y, z, half width, half depth) each.
    pub fn set_lamps(&mut self, all: &[[f32; 5]]) {
        self.lamps.clear();
        if all.len() <= MAX_LAMPS {
            let share = 1.0 / all.len().max(1) as f32;
            self.lamps.extend(all.iter().map(|l| [l[0], l[1], l[2], share, l[3].max(0.02), l[4].max(0.02)]));
            return;
        }
        let long = self.half[0] >= self.half[2];
        let r = if long { self.half[0] / self.half[2] } else { self.half[2] / self.half[0] };
        // (eight bays, not as many as fit: the lamps' loop is most of what a room costs, and from a bay of panels
        // the light is even anyway)
        let (a, b) = if r > 5.0 { (8, 1) } else { (4, 2) };
        let (nx, nz) = if long { (a, b) } else { (b, a) };
        for i in 0..nx {
            for j in 0..nz {
                let cell = |v: f32, h: f32, n: usize| (((v / h + 1.0) * 0.5 * n as f32) as usize).min(n - 1);
                let here: Vec<_> = all.iter().filter(|l| cell(l[0], self.half[0], nx) == i && cell(l[2], self.half[2], nz) == j).collect();
                if here.is_empty() {
                    continue;
                }
                let n = here.len() as f32;
                let lo = |k: usize, e: usize| here.iter().map(|l| l[k] - l[e]).fold(f32::MAX, f32::min);
                let hi = |k: usize, e: usize| here.iter().map(|l| l[k] + l[e]).fold(f32::MIN, f32::max);
                let (x0, x1, z0, z1) = (lo(0, 3), hi(0, 3), lo(2, 4), hi(2, 4));
                let y = here.iter().map(|l| l[1]).sum::<f32>() / n;
                self.lamps.push([(x0 + x1) * 0.5, y, (z0 + z1) * 0.5, n / all.len() as f32, ((x1 - x0) * 0.5).max(0.02), ((z1 - z0) * 0.5).max(0.02)]);
            }
        }
    }

    /// Windows, those next to each other on one side taken together while there are more than the shader takes.
    pub fn set_windows(&mut self, mut all: Vec<[f32; 5]>) {
        all.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        while all.len() > MAX_WINDOWS {
            let gap = |i: usize| if all[i][0] == all[i + 1][0] { all[i + 1][1] - all[i][1] } else { f32::MAX };
            let k = (0..all.len() - 1).min_by(|a, b| gap(*a).total_cmp(&gap(*b))).unwrap();
            if gap(k) == f32::MAX {
                all.truncate(MAX_WINDOWS);
                break;
            }
            let (a, b) = (all[k], all[k + 1]);
            // (as much glass as before, spread over both places)
            let area = a[3] * a[4] + b[3] * b[4];
            let h = a[4].max(b[4]);
            let w = area / h;
            all[k] = [a[0], (a[1] * a[3] + b[1] * b[3]) / (a[3] + b[3]), (a[2] + b[2]) * 0.5, w, h];
            all.remove(k + 1);
        }
        self.windows = all;
    }

    /// The share of the light meeting the surfaces that comes back again and again, per square metre: for each colour
    /// r / (S (1 - r)), with r the mean reflectance and S the room's whole surface.
    pub fn gain(&self) -> [f32; 3] {
        let [x, y, z] = self.half.map(|h| h * 2.0);
        let (flat, wall) = (x * z, 2.0 * (x + z) * y);
        // (furniture takes its part)
        let filled = self.boxes.iter().map(|b| b[3] * b[4] * 4.0).sum::<f32>() / flat;
        let s = 2.0 * flat + wall;
        // (what a wooden floor or a coloured wall gives to the light, the eye mostly takes for the light's own colour)
        let grey = |m: usize, c: usize| {
            let k = self.colors[m];
            let l = k[0] * 0.2126 + k[1] * 0.7152 + k[2] * 0.0722;
            l + (k[c] - l) * 0.55
        };
        std::array::from_fn(|c| {
            let floor = grey(0, c) * (1.0 - 0.4 * filled.min(1.0));
            let r = ((floor * flat + grey(1, c) * wall + grey(2, c) * flat) / s).clamp(0.02, 0.68);
            r / (s * (1.0 - r))
        })
    }
}

/// A room ready for the GPU: its header, the description it points at, and the plain light it falls back to.
pub struct RoomGpu {
    /// metres from the camera to its walls (0 inside)
    pub dist: f32,
    pub header: LightGpu,
    pub data: Vec<[f32; 4]>,
    pub lamp: LightGpu,
}

impl RoomGpu {
    /// Whether an open fire lights it.
    pub fn by_fire(&self) -> bool {
        self.data[HEAD - 1][3] > 0.0
    }
}

fn pack(a: f32, b: f32) -> f32 {
    let q = |v: f32| (v * 64.0).round().clamp(0.0, 4095.0);
    q(a) + q(b) / 4096.0
}

/// `rel`: the entity's place from the camera; `axes`: its frame in render space; `lamp`: its light as a plain one
/// (colour, strength and flicker come from there); `on`: whether the lamps burn. By day the windows light the room
/// without them.
pub fn gpu(r: &RoomLight, rel: DVec3, axes: DMat3, lamp: LightGpu, on: bool) -> RoomGpu {
    let c = (rel + axes * Vec3::from(r.centre).as_dvec3()).as_vec3();
    let half = Vec3::from(r.half);
    let q = (axes.transpose() * -c.as_dvec3()).as_vec3();
    let dist = (q.abs() - half).max(Vec3::ZERO).length();
    let x = (axes * DVec3::X).as_vec3();
    let header = LightGpu { pos_range: [c.x, c.y, c.z, half.length() + 0.5], color: [0.0, 0.0, 0.0, -3.0], dir_inner: [x.x, x.y, x.z, half.x], shadow: [-1.0, half.y, 0.0, half.z] };
    let hue = [0, 1, 2].map(|i| if on { lamp.color[i] / 3.0 } else { 0.0 });
    let lamp = if on { lamp } else { LightGpu { color: [0.0, 0.0, 0.0, lamp.color[3]], ..lamp } };
    // (indoors the eye and a camera take most of a lamp's warmth for white: a quarter of it stays)
    let luma = hue[0] * 0.2126 + hue[1] * 0.7152 + hue[2] * 0.0722;
    let flux = hue.map(|h| (luma + (h - luma) * 0.25) * r.flux);
    let gain = r.gain();
    // (discs that throw a pool, interior.rs `disc`: less of their light goes round the walls)
    let gain = if (0.1..0.2).contains(&r.round) { gain.map(|g| g * 0.45) } else { gain };
    let mut data = Vec::with_capacity(HEAD + r.lamps.len() + r.windows.len() + r.boxes.len());
    let v = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
    data.push(v(std::array::from_fn(|i| if r.lamps.is_empty() { 0.0 } else { flux[i] * gain[i] }), r.lamps.len() as f32));
    data.push(v(gain, r.windows.len() as f32));
    data.push(v(r.colors[0], r.boxes.len() as f32));
    data.push(v(r.colors[1], if r.open { 1.0 } else { 0.0 }));
    data.push(v(r.colors[2], r.round));
    data.push(v(flux, 0.0));
    // which way the windows look, on the whole
    let mut out = Vec3::ZERO;
    for w in &r.windows {
        out += [Vec3::NEG_Z, Vec3::X, Vec3::Z, Vec3::NEG_X][w[0] as usize & 3] * (w[3] * w[4]);
    }
    data.push(v((axes * out.normalize_or_zero().as_dvec3()).as_vec3().to_array(), 0.0));
    // (counted from the room's corner, so that no place is 0: that is for none)
    let fire_at = r.fire_at.map_or(0.0, |[x, z]| pack((x + r.half[0]).max(0.05), (z + r.half[2]).max(0.05)));
    data.push(v(std::array::from_fn(|i| FIRE[i] * r.fire * gain[i]), fire_at));
    debug_assert_eq!(data.len(), HEAD);
    for l in &r.lamps {
        // (x, z, half sizes, and in one number the height and the share of the light: one read a lamp)
        data.push([l[0], l[2], pack(l[4], l[5]), (l[1] * 64.0).floor() + l[3].clamp(0.0, 1.0) * 0.999]);
    }
    let whole = |d: &mut Vec<[f32; 4]>| d.resize(d.len().next_multiple_of(4), [0.0; 4]);
    whole(&mut data);
    data.extend(r.windows.iter().map(|w| [w[1], w[2], w[0], pack(w[3], w[4])]));
    whole(&mut data);
    data.extend(r.boxes.iter().map(|b| [b[0], b[1], b[2], pack(b[3], b[4])]));
    RoomGpu { dist, header, data, lamp }
}

/// The rooms of a frame: the headers of the nearest, their descriptions in whole slots, and the plain lights of the
/// rest. A header's `color.w` is -(3 + first slot of its description, counted from the first one's).
pub fn pick(mut rooms: Vec<RoomGpu>) -> (Vec<LightGpu>, Vec<LightGpu>, Vec<LightGpu>) {
    rooms.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    let (mut heads, mut data, mut plain) = (vec![], vec![], vec![]);
    for r in rooms {
        let slots = r.data.len().div_ceil(4);
        if heads.len() >= MAX_ROOMS || data.len() + slots > MAX_SLOTS || r.dist > REACH {
            plain.push(r.lamp);
            continue;
        }
        heads.push(LightGpu { color: [0.0, 0.0, 0.0, -3.0 - data.len() as f32], ..r.header });
        for s in r.data.chunks(4) {
            let g = |i: usize| s.get(i).copied().unwrap_or_default();
            data.push(LightGpu { pos_range: g(0), color: g(1), dir_inner: g(2), shadow: g(3) });
        }
    }
    (heads, data, plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn office() -> RoomLight {
        let mut r = RoomLight { half: [8.0, 1.4, 5.0], flux: 30.0, colors: [[0.2; 3], [0.7; 3], [0.8; 3]], ..Default::default() };
        r.set_lamps(&(0..40).map(|i| [(i % 8) as f32 * 2.0 - 7.0, 1.36, (i / 8) as f32 * 2.0 - 4.0, 0.3, 0.3]).collect::<Vec<_>>());
        r.set_windows((0..12).map(|i| [0.0, i as f32 * 1.2 - 6.6, 0.2, 0.5, 0.7]).collect());
        r
    }

    #[test]
    fn many_lamps_and_windows_become_few_without_losing_light() {
        let r = office();
        r.check().unwrap();
        assert!(r.lamps.len() <= MAX_LAMPS && r.lamps.len() >= 6);
        assert!((r.lamps.iter().map(|l| l[3]).sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(r.windows.len(), MAX_WINDOWS);
        let glass: f32 = r.windows.iter().map(|w| w[3] * w[4]).sum();
        assert!((glass - 12.0 * 0.35).abs() < 0.01, "{glass}");
        assert!(r.gain()[0] > 0.0);
    }

    #[test]
    fn the_nearest_rooms_get_headers_that_find_their_description() {
        let r = office();
        let lamp = LightGpu { pos_range: [0.0, 0.0, 0.0, 9.0], color: [3.0, 3.0, 3.0, -2.0], dir_inner: [0.0; 4], shadow: [-1.0, 0.1, 0.0, 0.0] };
        let rooms: Vec<RoomGpu> = (0..80).rev().map(|i| gpu(&r, DVec3::new(i as f64 * 1.0, 0.0, 0.0), DMat3::IDENTITY, lamp, true)).collect();
        assert_eq!(rooms.last().unwrap().dist, 0.0);
        let (heads, data, plain) = pick(rooms);
        assert_eq!(heads.len() + plain.len(), 80);
        assert!(heads.len() <= MAX_ROOMS && data.len() <= MAX_SLOTS);
        for h in &heads {
            let d = &data[(-3.0 - h.color[3]) as usize];
            assert_eq!(d.pos_range[3] as usize, r.lamps.len());
            assert_eq!(d.color[3] as usize, MAX_WINDOWS);
            // the first lamp: its place, its height and its share of the light
            let l = data[(-3.0 - h.color[3]) as usize + 2].pos_range;
            assert_eq!([l[0], l[1]], [r.lamps[0][0], r.lamps[0][2]]);
            assert!((l[3].floor() / 64.0 - r.lamps[0][1]).abs() < 0.02 && (l[3].fract() / 0.999 - r.lamps[0][3]).abs() < 1e-3);
            assert!(h.color[..3] == [0.0; 3] && h.shadow[2] == 0.0, "a header shines nothing itself");
        }
    }
}
