//! Eyes, teeth, tongue and eyelashes, and the facial blend shapes.
//!
//! Blend shapes are deformation fields written in the head frame (head units): each says how far a point of the
//! face moves at full weight. Every piece in the face's mesh (skin, brows, lashes, beard, teeth, tongue) is moved
//! by the same field, so the brows ride on the brow and the beard on the jaw. The visemes (the 15 mouth shapes the
//! cinematics lip-sync emits: `sil PP FF TH DD kk CH SS nn RR aa E ih oh ou`) are mixes of six mouth movements:
//! jaw open, pucker, widen, press, lower lip under the teeth, and tongue forward.

use super::body::{Body, Landmarks};
use super::sdf::lid_curve;
use super::Piece;
use glam::{Quat, Vec3};

/// What a point of the face is, for the blend shapes: skin moves by the field; the upper teeth stay; the lower
/// teeth ride the jaw; the tongue rides the jaw and moves on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surf {
    Skin,
    UpperTeeth,
    LowerTeeth,
    Tongue,
}

pub const VISEMES: [&str; 15] = ["sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou"];
/// (jaw, pucker, wide, press, lip_under, tongue) for each viseme
const VISEME_MIX: [[f32; 6]; 15] = [
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 0.15, 0.0, 1.0, 0.0, 0.0],
    [0.12, 0.0, 0.15, 0.0, 1.0, 0.0],
    [0.25, 0.0, 0.1, 0.0, 0.0, 1.0],
    [0.3, 0.0, 0.25, 0.0, 0.0, 0.6],
    [0.35, 0.0, 0.25, 0.0, 0.0, 0.0],
    [0.22, 0.75, 0.0, 0.0, 0.0, 0.2],
    [0.1, 0.0, 0.55, 0.0, 0.0, 0.0],
    [0.25, 0.0, 0.2, 0.0, 0.0, 0.6],
    [0.25, 0.55, 0.0, 0.0, 0.0, 0.3],
    [0.85, 0.0, 0.25, 0.0, 0.0, 0.0],
    [0.45, 0.0, 0.65, 0.0, 0.0, 0.0],
    [0.3, 0.0, 0.5, 0.0, 0.0, 0.0],
    [0.6, 0.65, 0.0, 0.0, 0.0, 0.0],
    [0.3, 1.0, 0.0, 0.0, 0.0, 0.0],
];

/// Every blend shape the generator makes, in order (`sil`, the rest shape, has none).
pub fn morph_names() -> Vec<&'static str> {
    let mut v = vec!["blink_l", "blink_r", "blink", "eyes_wide", "eyes_narrow", "brow_up", "brow_down", "brow_inner_up", "smile", "smile_left", "frown", "cheek_raise", "sneer", "jaw_open"];
    v.extend(VISEMES.iter().skip(1));
    v
}

/// Other names the same shapes go by (the cinematics' expression names; the common viseme spellings).
pub fn alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "brow_raise" => "brow_up",
        "eyes_closed" | "eyesclosed" => "blink",
        "mbp" | "pp" | "m" | "b" | "p" => "PP",
        "fv" | "ff" | "f" | "v" => "FF",
        "th" => "TH",
        "dd" | "d" | "t" => "DD",
        "kk" | "k" | "g" => "kk",
        "ch" | "sh" | "j" => "CH",
        "ss" | "s" | "z" => "SS",
        "nn" | "n" | "l" => "nn",
        "rr" | "r" => "RR",
        "a" | "ah" => "aa",
        "e" | "ee" => "E",
        "i" | "ih" => "ih",
        "o" | "oh" => "oh",
        "u" | "oo" | "ou" | "w" => "ou",
        _ => return None,
    })
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn gauss(d2: f32, s: f32) -> f32 {
    (-d2 / (2.0 * s * s)).exp()
}

/// The face's deformation fields.
pub struct Fields<'a> {
    pub m: &'a Landmarks,
}

impl Fields<'_> {
    /// Displacement in model space of a model-space point for one blend shape at full weight.
    pub fn delta(&self, target: &str, p: Vec3, surf: Surf) -> Vec3 {
        let hf = &self.m.head;
        let q = hf.local(p);
        let d = match target {
            "blink_l" => self.blink(q, 0, 1.0),
            "blink_r" => self.blink(q, 1, 1.0),
            "blink" => self.blink(q, 0, 1.0) + self.blink(q, 1, 1.0),
            "eyes_wide" => self.blink(q, 0, -0.35) + self.blink(q, 1, -0.35),
            "eyes_narrow" => self.blink(q, 0, 0.4) + self.blink(q, 1, 0.4) + self.cheek(q, 0.5, surf),
            "brow_up" => self.brow(q, 1.0, 0.0),
            "brow_down" => self.brow(q, -0.8, 0.8),
            "brow_inner_up" => self.brow_inner(q),
            "smile" => self.corners(q, 1.0, 1.0, surf) + self.cheek(q, 1.0, surf),
            "smile_left" => self.corners(q, 1.0, 0.0, surf) + self.cheek_side(q, 1.0, surf),
            "frown" => self.corners(q, -0.8, -0.8, surf),
            "cheek_raise" => self.cheek(q, 1.0, surf),
            "sneer" => self.sneer(q, surf),
            "jaw_open" => self.jaw(q, 1.0, surf),
            v => match VISEMES.iter().position(|x| *x == v) {
                Some(i) => {
                    let m = VISEME_MIX[i];
                    self.jaw(q, m[0] * 0.75, surf) + self.pucker(q, m[1], surf) + self.wide(q, m[2], surf) + self.press(q, m[3], surf) + self.lip_under(q, m[4], surf) + self.tongue(q, m[5], surf)
                }
                None => Vec3::ZERO,
            },
        };
        hf.dir(d * hf.hh)
    }

    /// Eye i's lids moving: amount 1 closes them; negative opens wider.
    fn blink(&self, q: Vec3, i: usize, amount: f32) -> Vec3 {
        let m = self.m;
        let hf = &m.head;
        let c = hf.local(m.eyes[i]);
        let re = m.eye_r / hf.hh;
        let v = q - c;
        let rho = v.length();
        if rho < 1e-6 || rho > re * 2.6 {
            return Vec3::ZERO;
        }
        let side = if i == 0 { 1.0 } else { -1.0 };
        let dir = v / rho;
        let [inner, outer, half_h, tilt] = m.eye_open;
        let th = (dir.x * side).atan2(dir.z);
        let ph = dir.y.clamp(-1.0, 1.0).asin();
        let tm = if th > 0.0 { outer } else { inner };
        let tt = (th / tm).abs();
        if tt > 1.35 {
            return Vec3::ZERO;
        }
        let (mid, hgt) = lid_curve(th, th / tm, half_h, tilt);
        let radial = 1.0 - sstep(1.15, 2.5, rho / re);
        let corner = 1.0 - sstep(0.96, 1.3, tt);
        let (dphi, fall) = if ph > mid {
            // upper lid: the margin travels down to meet the lower one
            let above = ph - (mid + hgt);
            (-(1.7 * hgt) * amount, 1.0 - sstep(0.1, 0.95, above))
        } else {
            let below = (mid - hgt) - ph;
            ((0.3 * hgt) * amount, 1.0 - sstep(0.05, 0.6, below))
        };
        let a = dphi * fall * radial * corner;
        if a == 0.0 {
            return Vec3::ZERO;
        }
        // Travel along the meridian so the margins also meet away from the pupil.
        let (sn, cs) = (ph + a).sin_cos();
        Vec3::new(side * th.sin() * cs, sn, th.cos() * cs) * rho - v
    }

    fn brow(&self, q: Vec3, up: f32, together: f32) -> Vec3 {
        // the brows and the forehead above them, fading up to the hairline
        let fw = sstep(-0.1, 0.06, q.z);
        let band = sstep(-0.02, 0.07, q.y) * (1.0 - sstep(0.22, 0.48, q.y)) * (1.0 - sstep(0.24, 0.34, q.x.abs())) * fw;
        // the upper lids follow a little
        let lid = (1.0 - sstep(-0.02, 0.06, q.y)).min(sstep(-0.06, 0.02, q.y)) * 0.35 * (1.0 - sstep(0.24, 0.3, q.x.abs())) * fw;
        let w = band + lid;
        let inner = 1.0 - sstep(0.04, 0.2, q.x.abs());
        Vec3::new(-q.x.signum() * together * 0.012 * inner, 0.035 * up * (if up < 0.0 { 0.4 + 0.6 * inner } else { 1.0 }), -0.004 * up.abs()) * w
    }

    fn brow_inner(&self, q: Vec3) -> Vec3 {
        let fw = sstep(-0.1, 0.06, q.z);
        let band = sstep(-0.02, 0.07, q.y) * (1.0 - sstep(0.2, 0.4, q.y)) * fw;
        let inner = 1.0 - sstep(0.03, 0.17, q.x.abs());
        Vec3::new(0.0, 0.03, 0.0) * band * inner
    }

    fn mouth_w(&self, q: Vec3, surf: Surf) -> f32 {
        if surf != Surf::Skin {
            return 0.0;
        }
        let m = self.m;
        // around the mouth, in front of the jaw hinge
        let d2 = (q.x / (m.mouth_half * 1.9)).powi(2) + ((q.y - m.mouth_v) / 0.16).powi(2);
        sstep(-0.12, 0.04, q.z) * gauss(d2, 0.55)
    }

    /// Mouth corners up (u) and out (o).
    fn corners(&self, q: Vec3, up: f32, both: f32, surf: Surf) -> Vec3 {
        if surf != Surf::Skin {
            return Vec3::ZERO;
        }
        let m = self.m;
        let mut out = Vec3::ZERO;
        for (sd, w) in [(1.0f32, 1.0), (-1.0, both)] {
            if w == 0.0 {
                continue;
            }
            let c = Vec3::new(sd * m.mouth_half, m.mouth_v, m.lip_w - 0.06);
            let d2 = (q - c).length_squared();
            let g = gauss(d2, 0.055) * sstep(-0.15, 0.0, q.z);
            out += Vec3::new(sd * 0.022 * up.max(0.0) + sd * 0.006 * up.min(0.0), 0.03 * up, -0.018 * up.max(0.0)) * g * w;
        }
        out
    }

    fn cheek(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        self.cheek_one(q, a, 1.0, surf) + self.cheek_one(q, a, -1.0, surf)
    }
    fn cheek_side(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        self.cheek_one(q, a, 1.0, surf)
    }
    fn cheek_one(&self, q: Vec3, a: f32, sd: f32, surf: Surf) -> Vec3 {
        if surf != Surf::Skin {
            return Vec3::ZERO;
        }
        let c = Vec3::new(sd * 0.17, -0.13, 0.05);
        let g = gauss((q - c).length_squared(), 0.06) * sstep(-0.1, 0.02, q.z);
        Vec3::new(0.0, 0.014, 0.008) * g * a
    }

    fn sneer(&self, q: Vec3, surf: Surf) -> Vec3 {
        if surf != Surf::Skin {
            return Vec3::ZERO;
        }
        let c = Vec3::new(0.07, -0.22, 0.12);
        let g = gauss((q - c).length_squared(), 0.045);
        Vec3::new(0.0, 0.018, 0.0) * g
    }

    /// The jaw turning about its hinge (amount 1: about 15 degrees).
    fn jaw(&self, q: Vec3, amount: f32, surf: Surf) -> Vec3 {
        if amount == 0.0 {
            return Vec3::ZERO;
        }
        let m = self.m;
        let pivot = m.head.local(m.jaw_pivot);
        let w = match surf {
            Surf::UpperTeeth => 0.0,
            Surf::LowerTeeth | Surf::Tongue => 1.0,
            Surf::Skin => {
                // below the mouth line, in front of the ears; the throat stretches (fades down the neck)
                let below = 1.0 - sstep(m.mouth_v - 0.005, m.mouth_v + 0.012, q.y);
                let corner = 1.0 - sstep(m.mouth_half * 0.8, m.mouth_half * 2.4, q.x.abs()) * sstep(m.mouth_v - 0.12, m.mouth_v + 0.02, q.y);
                let front = sstep(-0.36, -0.18, q.z);
                let neck = sstep(-0.66, -0.47, q.y) * sstep(-0.25, -0.02, q.z).max(sstep(-0.6, -0.5, q.y));
                (below * corner.max(0.0) * front * neck).clamp(0.0, 1.0)
            }
        };
        if w == 0.0 {
            return Vec3::ZERO;
        }
        let ang = 15f32.to_radians() * amount * w;
        let v = q - pivot;
        // opening turns the chin down and back: positive rotation about +x takes +z towards -y
        let r = Quat::from_axis_angle(Vec3::X, ang);
        (r * v) - v
    }

    fn lips(&self, q: Vec3, surf: Surf) -> (f32, f32, f32) {
        // (weight on the lips, upper 1 / lower 0, distance from the middle 0..1)
        let m = self.m;
        let w = self.mouth_w(q, surf) * (1.0 - sstep(0.06, 0.13, (q.y - m.mouth_v).abs()));
        let upper = sstep(m.mouth_v - 0.004, m.mouth_v + 0.004, q.y);
        (w, upper, (q.x.abs() / m.mouth_half).min(1.3))
    }

    fn pucker(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        if a == 0.0 {
            return Vec3::ZERO;
        }
        let (w, _, x) = self.lips(q, surf);
        Vec3::new(-q.x * 0.38, 0.0, 0.03 * (1.0 - 0.5 * x)) * w * a
    }

    fn wide(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        if a == 0.0 {
            return Vec3::ZERO;
        }
        let (w, _, x) = self.lips(q, surf);
        Vec3::new(q.x.signum() * 0.025 * x.min(1.0), 0.004, -0.01 * x) * w * a
    }

    fn press(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        if a == 0.0 {
            return Vec3::ZERO;
        }
        let (w, _, _) = self.lips(q, surf);
        let m = self.m;
        let toward = (m.mouth_v - q.y).clamp(-0.03, 0.03) * 0.35;
        Vec3::new(0.0, toward, -0.006) * w * a
    }

    fn lip_under(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        if a == 0.0 {
            return Vec3::ZERO;
        }
        let (w, upper, _) = self.lips(q, surf);
        Vec3::new(0.0, 0.022, -0.028) * w * (1.0 - upper) * a
    }

    fn tongue(&self, q: Vec3, a: f32, surf: Surf) -> Vec3 {
        if a == 0.0 || surf != Surf::Tongue {
            return Vec3::ZERO;
        }
        let m = self.m;
        let tip = sstep(m.lip_w - 0.25, m.lip_w - 0.08, q.z);
        Vec3::new(0.0, 0.035, 0.06) * tip * a
    }
}

// ------------------------------------------------------------------ meshes

/// A UV sphere: rings from the back pole (-w) to the front pole (+w) of a frame.
#[allow(clippy::too_many_arguments)]
fn sphere_piece(p: &mut Piece, c: Vec3, r: f32, rot: Quat, rings: usize, segs: usize, col: &dyn Fn(Vec3) -> [f32; 4], cap: f32) {
    // cap: the largest angle from the front pole to make (pi: the whole sphere)
    let base = p.pos.len() as u32;
    for i in 0..=rings {
        let a = cap * i as f32 / rings as f32; // 0 at the front pole
        for j in 0..=segs {
            let t = std::f32::consts::TAU * j as f32 / segs as f32;
            let d = Vec3::new(a.sin() * t.cos(), a.sin() * t.sin(), a.cos());
            p.pos.push(c + rot * (d * r));
            p.nrm.push(rot * d);
            p.col.push(col(d));
            p.uv.push([j as f32 / segs as f32, i as f32 / rings as f32]);
        }
    }
    let row = segs as u32 + 1;
    for i in 0..rings as u32 {
        for j in 0..segs as u32 {
            let (a, b, c2, d) = (base + i * row + j, base + i * row + j + 1, base + (i + 1) * row + j + 1, base + (i + 1) * row + j);
            p.tris.push([a, d, c2]);
            p.tris.push([a, c2, b]);
        }
    }
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Eyeballs (sclera, iris, pupil in the vertex colours) and the clear corneas over them.
pub fn eyes(body: &Body, iris: [f32; 3], age: f32) -> (Piece, Piece) {
    let m = &body.marks;
    let mut eye = Piece::new("eyes", super::Mat::Eye);
    let mut cornea = Piece::new("cornea", super::Mat::Cornea);
    let iris_a = super::bake::IRIS_A; // half angle of the iris (radians)
    let pupil_a = super::bake::PUPIL_A;
    let sclera = if age > 60.0 { [0.62, 0.58, 0.5] } else { [0.72, 0.68, 0.64] };
    for (i, c) in m.eyes.iter().enumerate() {
        let side = if i == 0 { 1.0 } else { -1.0 };
        // looking ahead, turned out a touch
        let fwd = m.head.dir(Vec3::new(side * 0.03, -0.02, 1.0).normalize());
        let rot = super::sdf::frame(m.head.dir(Vec3::Y), fwd);
        let col = |d: Vec3| -> [f32; 4] {
            let a = d.z.clamp(-1.0, 1.0).acos();
            let ang = d.y.atan2(d.x);
            let c3 = if a < pupil_a {
                [0.004, 0.004, 0.004]
            } else if a < iris_a {
                // fibres and a darker collarette and rim
                let t = (a - pupil_a) / (iris_a - pupil_a);
                let fib = 0.85 + 0.15 * ((ang * 37.0).sin() * (ang * 13.0 + t * 9.0).cos());
                let ring = if t > 0.86 { 0.45 } else if t < 0.2 { 0.75 } else { 1.0 };
                let inner = mix3([iris[0] * 1.4 + 0.05, iris[1] * 1.2 + 0.03, iris[2] * 0.8], iris, sstep(0.0, 0.45, t));
                [inner[0] * fib * ring, inner[1] * fib * ring, inner[2] * fib * ring]
            } else {
                // white, warmer and veined towards the corners
                let vein = ((ang * 9.0).sin() * (a * 14.0).cos()).max(0.0) * sstep(0.9, 1.6, a) * 0.25;
                let limbus = 1.0 - 0.35 * (1.0 - sstep(iris_a, iris_a + 0.12, a));
                [sclera[0] * limbus, sclera[1] * limbus * (1.0 - vein), sclera[2] * limbus * (1.0 - vein * 1.2)]
            };
            [c3[0], c3[1], c3[2], 1.0]
        };
        let start = eye.pos.len();
        sphere_piece(&mut eye, *c, m.eye_r, rot, 24, 36, &col, std::f32::consts::PI);
        let inv = rot.inverse();
        for k in start..eye.pos.len() {
            eye.bone.push(body.bone(if i == 0 { "eye_l" } else { "eye_r" }));
            // (the baked eye texture: bake.rs eye_uv; the vertex colours stand in while it loads)
            let d = inv * eye.nrm[k];
            eye.uv[k] = super::bake::eye_uv(d);
            // the iris is not on the ball's surface but a flat, slightly dished disc behind the cornea: so the
            // cornea's bulge stands in front of it with clear depth between (parallax, and light caught in it)
            let a = d.z.clamp(-1.0, 1.0).acos();
            if a < iris_a {
                let plane = iris_a.cos();
                let dish = 0.035 * (1.0 - (a / iris_a).powi(2));
                let l = d * (plane / d.z.max(1e-3)) - Vec3::Z * dish;
                eye.pos[k] = *c + rot * (l * m.eye_r);
                eye.nrm[k] = rot * Vec3::new(d.x * 0.25, d.y * 0.25, 1.0).normalize();
            }
        }
        // the cornea: a cap of a smaller sphere bulging in front of the iris
        let rc = m.eye_r * 0.66;
        let cc = *c + fwd * (m.eye_r * 0.4);
        let start = cornea.pos.len();
        sphere_piece(&mut cornea, cc, rc, rot, 6, 28, &|_| [1.0, 1.0, 1.0, 0.1], 1.0);
        for _ in start..cornea.pos.len() {
            cornea.bone.push(body.bone(if i == 0 { "eye_l" } else { "eye_r" }));
        }
    }
    (eye, cornea)
}

/// A small rounded block (8 corners pushed out to a rounded shape): a tooth.
fn block(p: &mut Piece, c: Vec3, half: Vec3, rot: Quat, col: [f32; 4], surf: Surf) {
    // a 4x4x4 grid on the box surface, pushed towards a rounded box
    let n = 3usize;
    let base = p.pos.len() as u32;
    let mut idx = std::collections::HashMap::new();
    let mut quads = vec![];
    for face in 0..6 {
        let (ax, s) = (face / 2, if face % 2 == 0 { -1.0f32 } else { 1.0 });
        let (u, v) = ((ax + 1) % 3, (ax + 2) % 3);
        let mut grid = vec![];
        for i in 0..=n {
            for j in 0..=n {
                let mut g = [0i32; 3];
                g[ax] = if s > 0.0 { n as i32 } else { 0 };
                g[u] = i as i32;
                g[v] = j as i32;
                let key = (g[0], g[1], g[2]);
                let id = *idx.entry(key).or_insert_with(|| {
                    let mut l = Vec3::new(g[0] as f32, g[1] as f32, g[2] as f32) / n as f32 * 2.0 - Vec3::ONE;
                    // round the corners
                    let ln = l.normalize();
                    l = l * 0.55 + ln * 0.45 * l.abs().max_element();
                    p.pos.push(c + rot * (l * half));
                    p.nrm.push(rot * (l / half).normalize());
                    p.col.push(col);
                    p.uv.push([0.0, 0.0]);
                    p.surf.push(surf);
                    p.pos.len() as u32 - 1
                });
                grid.push(id);
            }
        }
        for i in 0..n {
            for j in 0..n {
                let (a, b, c2, d) = (grid[i * (n + 1) + j], grid[(i + 1) * (n + 1) + j], grid[(i + 1) * (n + 1) + j + 1], grid[i * (n + 1) + j + 1]);
                quads.push(if s > 0.0 { [a, b, c2, d] } else { [a, d, c2, b] });
            }
        }
    }
    let _ = base;
    for [a, b, c2, d] in quads {
        p.tris.push([a, b, c2]);
        p.tris.push([a, c2, d]);
    }
}

/// Teeth in two arches, gums above and below, and the tongue.
pub fn mouth(body: &Body, age: f32) -> Piece {
    let m = &body.marks;
    let hf = &m.head;
    let hh = hf.hh;
    let mut p = Piece::new("teeth", super::Mat::Teeth);
    let child = 1.0 - sstep(8.0, 16.0, age);
    let tooth = if age > 65.0 { [0.62, 0.55, 0.42, 1.0] } else { [0.78, 0.74, 0.66, 1.0] };
    let gum = [0.55, 0.16, 0.16, 1.0];
    // the arch: a parabola behind the lips
    let front = m.lip_w - 0.075;
    let arch = |t: f32| -> (Vec3, Vec3) {
        // t -1 .. 1 around the arch; returns point and outward normal in head units
        let x = t * 0.095;
        let z = front - 0.11 * t * t;
        let n = Vec3::new(0.22 * t, 0.0, 0.095).normalize();
        (Vec3::new(x, m.mouth_v, z), n)
    };
    let count = 7;
    for (upper, surf) in [(true, Surf::UpperTeeth), (false, Surf::LowerTeeth)] {
        for i in 0..count * 2 {
            let t = (i as f32 + 0.5) / count as f32 - 1.0;
            let (c, n) = arch(t * 0.98);
            let front_tooth = 1.0 - t.abs();
            let tw = 0.026 + 0.012 * front_tooth * (if upper { 1.0 } else { 0.6 });
            let th = (0.04 + 0.012 * front_tooth) * (1.0 - 0.15 * child);
            let y = if upper { 0.003 + th * 0.5 } else { -0.004 - th * 0.5 };
            let rot = hf.rot * Quat::from_rotation_y(n.x.atan2(n.z));
            let center = hf.p(c.x, c.y + y, c.z - if upper { 0.0 } else { 0.006 });
            block(&mut p, center, Vec3::new(tw * 0.5, th * 0.5, (0.025 + 0.02 * (1.0 - front_tooth)) * 0.5) * hh, rot, tooth, surf);
            // gum over the root
            let gy = if upper { y + th * 0.55 } else { y - th * 0.55 };
            block(&mut p, hf.p(c.x, c.y + gy, c.z - 0.006 - if upper { 0.0 } else { 0.006 }), Vec3::new(tw * 0.55, 0.018, 0.022) * hh, rot, gum, surf);
        }
    }
    // tongue
    let start = p.pos.len();
    let rot = hf.rot;
    let mut tongue = Piece::new("tongue", super::Mat::Teeth);
    sphere_piece(&mut tongue, hf.p(0.0, m.mouth_v - 0.035, front - 0.1), 0.085 * hh, rot, 10, 16, &|_| [0.5, 0.13, 0.14, 1.0], std::f32::consts::PI);
    // squash it flat and wide
    let tc = hf.p(0.0, m.mouth_v - 0.035, front - 0.1);
    for q in tongue.pos.iter_mut() {
        let l = hf.rot.inverse() * (*q - tc);
        *q = tc + hf.rot * Vec3::new(l.x * 0.95, l.y * 0.38, l.z * 1.15);
    }
    let base = p.pos.len() as u32;
    p.pos.extend(tongue.pos);
    p.nrm.extend(tongue.nrm);
    p.col.extend(tongue.col);
    p.uv.extend(tongue.uv);
    p.tris.extend(tongue.tris.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
    while p.surf.len() < p.pos.len() {
        p.surf.push(Surf::Tongue);
    }
    let _ = start;
    let head = body.bone("head");
    p.bone = vec![head; p.pos.len()];
    p
}

/// A curved strip of tear fluid along each lower lid, tapered towards both corners.
/// The inner edge meets the eye, the outer edge follows the rim. Like lashes it
/// follows the head and blink morphs, so looking around cannot turn it with the iris.
pub fn tear_line(body: &Body) -> Piece {
    let m = &body.marks;
    let [inner, outer, half_h, tilt] = m.eye_open;
    let mut p = Piece::new("tear_line", super::Mat::Cornea);
    p.morph = true;
    const STEPS: u32 = 24;
    for (&centre, side) in m.eyes.iter().zip([1.0, -1.0]) {
        for i in 0..=STEPS {
            let t = 1.92 * (i as f32 / STEPS as f32 - 0.5);
            let th = t * if t > 0.0 { outer } else { inner };
            let (mid, h) = lid_curve(th, t, half_h, tilt);
            let axis = Vec3::new(side * th.sin(), 0.0, th.cos());
            let first = p.pos.len() as u32;
            for (j, (lift, depth, slope)) in [(0.052, 0.0006, 0.8), (0.02, 0.0018, 0.4), (-0.012, 0.002, -0.15)].into_iter().enumerate() {
                let ph = mid - h + lift * (1.0 - t * t);
                let radial = axis * ph.cos() + Vec3::Y * ph.sin();
                p.pos.push(centre + m.head.dir(radial) * (m.eye_r + depth));
                p.nrm.push(m.head.dir((radial + Vec3::Y * slope).normalize()));
                p.col.push([0.96, 0.88, 0.84, 1.0]);
                p.uv.push([t * 0.5 + 0.5, j as f32 * 0.5]);
            }
            if i > 0 {
                for a in [first - 3, first - 2] {
                    let mut quad = [[a, a + 1, a + 3], [a + 1, a + 4, a + 3]];
                    for tri in &mut quad {
                        if side < 0.0 {
                            tri.swap(1, 2);
                        }
                    }
                    p.tris.extend(quad);
                }
            }
        }
    }
    p.bone = vec![body.bone("head"); p.pos.len()];
    p
}

/// Eyelashes: thin cards along each lid margin, both faces.
pub fn lashes(body: &Body, color: [f32; 3]) -> Piece {
    let m = &body.marks;
    let hf = &m.head;
    let mut p = Piece::new("lashes", super::Mat::Lash);
    let [inner, outer, half_h, tilt] = m.eye_open;
    let col = [color[0] * 0.3 + 0.004, color[1] * 0.3 + 0.004, color[2] * 0.3 + 0.004, 1.0];
    for (i, c) in m.eyes.iter().enumerate() {
        let side = if i == 0 { 1.0f32 } else { -1.0 };
        let cl = hf.local(*c);
        let r = (m.eye_r + 0.0019) / hf.hh;
        for (upper, len) in [(true, 0.04f32), (false, 0.018)] {
            let n = 14;
            let mut row = vec![];
            for k in 0..=n {
                let tt = -0.92 + 1.84 * k as f32 / n as f32;
                let th = if tt > 0.0 { tt * outer } else { tt * inner };
                let (mid, hgt) = lid_curve(th, tt, half_h, tilt);
                let ph = if upper { mid + hgt * 0.98 } else { mid - hgt * 0.98 };
                let dir = Vec3::new(side * th.sin() * ph.cos(), ph.sin(), th.cos() * ph.cos());
                let root = cl + dir * r;
                // lashes curl out and up (down for the lower lid)
                let out = (dir + Vec3::new(0.0, if upper { 0.9 } else { -0.7 }, 0.0)).normalize();
                let l = len * (0.45 + 0.55 * (1.0 - tt * tt).max(0.0));
                row.push((root, root + out * l));
            }
            let base = p.pos.len() as u32;
            for (k, (a, b)) in row.iter().enumerate() {
                for (tip, q) in [a, b].into_iter().enumerate() {
                    p.pos.push(hf.p(q.x, q.y, q.z));
                    p.nrm.push(hf.dir(Vec3::new(0.0, if upper { 1.0 } else { -1.0 }, 0.3).normalize()));
                    p.col.push(col);
                    // (strands run root to tip along v in the lash texture, bake.rs bake_lashes)
                    p.uv.push([k as f32 / n as f32 * if upper { 2.0 } else { 1.3 } + if upper { 0.0 } else { 0.37 }, tip as f32]);
                    p.surf.push(Surf::Skin);
                }
            }
            for k in 0..n as u32 {
                let (a, b, c2, d) = (base + 2 * k, base + 2 * k + 1, base + 2 * k + 3, base + 2 * k + 2);
                p.tris.push([a, b, c2]);
                p.tris.push([a, c2, d]);
                // back face
                p.tris.push([a, c2, b]);
                p.tris.push([a, d, c2]);
            }
        }
    }
    p.bone = vec![body.bone("head"); p.pos.len()];
    p
}

/// Expression lines a blend shape brings (frowning makes the lines between the brows, raising the brows the forehead
/// lines, smiling crow's feet and a deeper fold from the nose to the mouth): the change of a vertex's normal at
/// full weight, from a height field of grooves (metres). Baked into the blend shapes' normals, so the lines come
/// and go with the weights at no cost in the renderer.
pub fn expression_normal(b: &Body, name: &str, p: Vec3, n: Vec3) -> Vec3 {
    let hf = &b.marks.head;
    let field = |pp: Vec3| expression_height(b, name, hf.local(pp));
    let e = 0.0006;
    let h0 = field(p);
    if name.is_empty() {
        return Vec3::ZERO;
    }
    let g = Vec3::new(field(p + Vec3::X * e) - h0, field(p + Vec3::Y * e) - h0, field(p + Vec3::Z * e) - h0) / e;
    if g.length_squared() < 1e-8 {
        return Vec3::ZERO;
    }
    let gt = g - n * n.dot(g);
    (n - gt).normalize_or(n) - n
}

/// The grooves an expression adds, as a height in metres at a head-local point (head units).
pub fn expression_height(b: &Body, name: &str, q: Vec3) -> f32 {
    let m = &b.marks;
    let groove = |d: f32, w: f32| gauss(d * d, w);
    let front = sstep(-0.02, 0.08, q.z);
    match name {
        "brow_up" | "brow_inner_up" => {
            let wide = if name == "brow_up" { 0.24 } else { 0.13 };
            let fore = sstep(0.12, 0.17, q.y) * (1.0 - sstep(0.34, 0.4, q.y)) * (1.0 - sstep(wide - 0.06, wide, q.x.abs())) * front;
            let ph = q.y * 95.0 + (q.x * 7.0).sin() * 0.8 - if name == "brow_inner_up" { q.x.abs() * 6.0 } else { 0.0 };
            -fore * groove(ph.sin(), 0.25) * 0.0011
        }
        "frown" | "brow_down" => {
            let gl = (1.0 - sstep(0.01, 0.03, (q.x.abs() - 0.035).abs())) * sstep(0.03, 0.06, q.y) * (1.0 - sstep(0.15, 0.19, q.y)) * front;
            let bridge = (1.0 - sstep(0.04, 0.07, q.x.abs())) * groove(((q.y - 0.03) * 140.0).sin(), 0.3) * sstep(-0.02, 0.0, q.y) * (1.0 - sstep(0.05, 0.07, q.y)) * front;
            -(gl * 0.0012 + bridge * 0.0004)
        }
        "smile" | "smile_left" | "cheek_raise" | "eyes_narrow" => {
            let mut h = 0.0;
            for (k, sd) in [1.0f32, -1.0].into_iter().enumerate() {
                if name == "smile_left" && sd < 0.0 {
                    continue;
                }
                let eye = m.head.local(m.eyes[k]);
                let re = m.eye_r / m.head.hh;
                let corner = Vec3::new(sd * (eye.x.abs() + re * 1.25), eye.y - 0.01, eye.z - 0.03);
                let d = q - corner;
                let near = gauss(d.length_squared(), 0.05) * sstep(0.0, 0.015, d.x * sd);
                h -= near * groove((d.y.atan2(d.x * sd) * 7.0).sin(), 0.3) * 0.0009;
                // lines under the lower lid as the cheek rises
                let de = q - eye;
                let rr = (de.x * de.x + de.y * de.y).sqrt();
                h -= sstep(0.0, -0.02, de.y) * groove((rr / re - 1.7) * 5.0, 0.5) * 0.0004;
                if name != "eyes_narrow" {
                    // the fold from the nose to the mouth deepens
                    let a = Vec3::new(sd * 0.075, -0.19, 0.13);
                    let bb = Vec3::new(sd * 0.15, -0.37, 0.065);
                    let t = ((q - a).dot(bb - a) / (bb - a).length_squared()).clamp(0.0, 1.0);
                    let dl = (q - (a + (bb - a) * t)).length();
                    h -= groove(dl, 0.01) * 0.0018 * (1.0 - 0.4 * t);
                }
            }
            h
        }
        "sneer" => {
            // lines across the bridge of the nose
            let nose = (1.0 - sstep(0.05, 0.09, q.x.abs())) * sstep(-0.12, -0.08, q.y) * (1.0 - sstep(0.0, 0.03, q.y)) * front;
            -nose * groove((q.y * 120.0).sin(), 0.3) * 0.0006
        }
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{body, profile};
    use serde_json::json;

    #[test]
    fn iris_clearance_and_lid_closure() {
        for preset in ["ruth", "marcus", "lena", "maya"] {
            let body = body::build(&profile::resolve(&json!({"preset": preset})).unwrap());
            let m = &body.marks;
            let [inner, outer, h, tilt] = m.eye_open;
            let fields = Fields { m };
            for (&eye, side) in m.eyes.iter().zip([1.0, -1.0]) {
                // Even the recessed centre of the iris must be in front of the skin.
                for step in 0..12 {
                    let p = eye + m.head.dir(Vec3::Z) * (0.83 * m.eye_r + step as f32 * 0.002);
                    assert!(body.dist_with(p, None) > 0.0, "{preset} blocked pupil");
                }
                for t in [-0.7, 0.0, 0.7] {
                    let th = t * if t > 0.0 { outer } else { inner };
                    let (mid, half) = lid_curve(th, t, h, tilt);
                    let closed = |ph: f32| {
                        let d = Vec3::new(side * th.sin() * ph.cos(), ph.sin(), th.cos() * ph.cos());
                        let p = eye + m.head.dir(d) * (m.eye_r + 0.0019);
                        p + fields.delta("blink", p, Surf::Skin)
                    };
                    let gap = closed(mid + half).distance(closed(mid - half));
                    assert!(gap < 0.0001, "{preset}: gap {gap} at {t}");
                }
            }
            let tear = tear_line(&body);
            assert!(tear.morph && tear.pos.len() == 150 && tear.tris.len() == 192);
            for tri in &tear.tris {
                let [a, b, c] = tri.map(|i| tear.pos[i as usize]);
                assert!((b - a).cross(c - a).dot(tear.nrm[tri[0] as usize]) > 0.0);
            }
        }
    }
}
