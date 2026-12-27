//! Pieces of a drawn car while they are being made, and what they are made of.

use super::sheet::At;
use glam::DVec3;

/// Entity material of the built-in cars (shaders/entity.wgsl `car_surface`); the layer byte is one of the finishes below.
pub const M_CAR: u32 = 68;

/// Finishes of [`M_CAR`]. The shader's list is the same.
pub mod finish {
    pub const PAINT: u32 = 0;
    pub const PLASTIC: u32 = 1;
    pub const RUBBER: u32 = 2;
    pub const CHROME: u32 = 3;
    pub const ALLOY: u32 = 4;
    pub const GLOSS: u32 = 5;
    pub const UNDER: u32 = 6;
    pub const REFLECTOR: u32 = 7;
    pub const FABRIC: u32 = 8;
    pub const LEATHER: u32 = 9;
    pub const TREAD: u32 = 10;
    pub const SIDEWALL: u32 = 11;
    pub const DISC: u32 = 12;
    pub const PLATE: u32 = 13;
    pub const GAP: u32 = 14;
    pub const CARPET: u32 = 15;
    pub const TINTED: u32 = 16;
    pub const LENS: u32 = 17;
    pub const WOOD: u32 = 18;
    pub const GRILLE: u32 = 19;
    pub const BAND: u32 = 20;
    /// glass that has crazed all over but holds together
    pub const CRAZED: u32 = 21;
    /// a radiator's core: tubes and folded fins
    pub const RADIATOR: u32 = 22;
    /// paint on plastic: a bumper cracks and tears to its black plastic, not to steel
    pub const BUMPER: u32 = 23;
    /// what one sees of the gaps between panels from some way off: the paint, darkened
    pub const SHUT: u32 = 24;
    /// a reflex reflector: rows of tiny corner cubes behind red plastic
    pub const REFLEX: u32 = 25;
    /// The inside of a load bed: the body's colour without its varnish, scuffed.
    pub const BED: u32 = 26;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat {
    /// linear colour; alpha 1 where the car's paint goes
    pub col: [f32; 4],
    pub id: u32,
    pub layer: u32,
}

pub const fn car(c: [f32; 3], f: u32) -> Mat {
    Mat { col: [c[0], c[1], c[2], 0.0], id: M_CAR, layer: f }
}

pub const PAINT: Mat = Mat { col: [1.0; 4], id: M_CAR, layer: finish::PAINT };
/// The same paint on a bumper's plastic.
pub const BUMPER: Mat = Mat { layer: finish::BUMPER, ..PAINT };
/// Pressed steel in primer, behind the bumpers.
pub const PRIMED: Mat = car([0.075, 0.076, 0.08], finish::PLASTIC);
pub const RADIATOR: Mat = car([0.09, 0.092, 0.095], finish::RADIATOR);
pub const PLASTIC: Mat = car([0.022, 0.022, 0.023], finish::PLASTIC);
pub const GLOSS: Mat = car([0.008, 0.008, 0.009], finish::GLOSS);
pub const SEAL: Mat = car([0.012, 0.012, 0.012], finish::RUBBER);
pub const CHROME: Mat = car([0.72, 0.73, 0.75], finish::CHROME);
/// A driver's mirror: bright by what it shows, black in itself.
pub const MIRROR: Mat = car([0.06, 0.06, 0.065], finish::CHROME);
pub const ALLOY: Mat = car([0.50, 0.51, 0.53], finish::ALLOY);
pub const DARK_ALLOY: Mat = car([0.09, 0.09, 0.095], finish::ALLOY);
pub const CAST: Mat = car([0.2, 0.2, 0.21], finish::DISC);
pub const DISC: Mat = car([0.34, 0.33, 0.32], finish::DISC);
pub const UNDER: Mat = car([0.014, 0.014, 0.014], finish::UNDER);
pub const GAP: Mat = car([0.004, 0.004, 0.004], finish::GAP);
pub const BED: Mat = Mat { layer: finish::BED, ..PAINT };
pub const SHUT: Mat = Mat { layer: finish::SHUT, ..PAINT };
pub const REFLECTOR: Mat = car([0.75, 0.76, 0.78], finish::REFLECTOR);
pub const BOWL: Mat = car([0.03, 0.031, 0.034], finish::GLOSS);
pub const PLATE: Mat = car([0.72, 0.72, 0.69], finish::PLATE);
pub const TREAD: Mat = car([0.019, 0.019, 0.02], finish::TREAD);
pub const SIDEWALL: Mat = car([0.021, 0.021, 0.022], finish::SIDEWALL);
pub const FABRIC: Mat = car([0.05, 0.051, 0.055], finish::FABRIC);
pub const LEATHER: Mat = car([0.035, 0.034, 0.034], finish::LEATHER);
pub const LINER: Mat = car([0.42, 0.41, 0.385], finish::FABRIC);
pub const CARPET: Mat = car([0.02, 0.02, 0.022], finish::CARPET);
pub const DASH: Mat = car([0.028, 0.028, 0.03], finish::PLASTIC);
/// Seen from far off: glass with the dark of a cabin behind it.
pub const TINTED: Mat = car([0.012, 0.015, 0.016], finish::TINTED);
pub const CLEAR: Mat = Mat { col: [0.8, 0.86, 0.83, 0.0], id: 60, layer: 8 };
/// A clear lamp cover.
pub const COVER: Mat = Mat { col: [0.95, 0.96, 0.96, 0.0], id: 60, layer: 8 };

pub const HEAD: [f32; 3] = [0.8, 0.82, 0.8];
pub const AMBER: [f32; 3] = [0.75, 0.24, 0.015];
pub const RED: [f32; 3] = [0.33, 0.006, 0.006];

/// A lens that glows while the light function `f` (lights.rs) is on.
pub const fn lamp(c: [f32; 3], f: u32) -> Mat {
    Mat { col: [c[0], c[1], c[2], 0.0], id: 62, layer: f }
}

/// Coloured glass or plastic over a lamp that is off.
pub const fn lens(c: [f32; 3]) -> Mat {
    car(c, finish::LENS)
}

/// A piece being modelled: its vertices are bound to nodes of the groups in `on`.
#[derive(Default, Clone)]
pub struct Piece {
    pub name: String,
    pub on: Vec<&'static str>,
    pub pos: Vec<DVec3>,
    pub nor: Vec<DVec3>,
    pub uv: Vec<[f32; 2]>,
    pub mat: Vec<Mat>,
    pub idx: Vec<u32>,
    /// vertices that look different once a deform group has fired
    pub breaks: Vec<(String, std::ops::Range<usize>)>,
    /// a steering wheel: its middle, and its axis towards the driver
    pub turns: Option<(DVec3, DVec3)>,
    /// seen from some way off: lumps and bars are made of fewer faces
    pub plain: bool,
}

impl Piece {
    pub fn new(name: &str, on: &[&'static str]) -> Piece {
        Piece { name: name.into(), on: on.to_vec(), ..Default::default() }
    }
    pub fn vert(&mut self, p: DVec3, n: DVec3, m: Mat) -> u32 {
        // (side on: along and up; the shader's dirt and scratches are laid out in these)
        self.vert_uv(p, n, m, [(p.y + p.x * 0.37) as f32, p.z as f32])
    }
    pub fn vert_uv(&mut self, p: DVec3, n: DVec3, m: Mat, uv: [f32; 2]) -> u32 {
        self.pos.push(p);
        self.nor.push(n.normalize_or(DVec3::Z));
        self.mat.push(m);
        self.uv.push(uv);
        self.pos.len() as u32 - 1
    }
    /// A triangle that faces the way its corners' normals do; nothing if it has no area.
    pub fn face(&mut self, a: u32, b: u32, c: u32) {
        let [p, q, r] = [a, b, c].map(|i| self.pos[i as usize]);
        let x = (q - p).cross(r - p);
        if x.length_squared() < 1e-16 {
            return;
        }
        let n = self.nor[a as usize] + self.nor[b as usize] + self.nor[c as usize];
        self.idx.extend(if x.dot(n) < 0.0 { [a, c, b] } else { [a, b, c] });
    }
    pub fn quad(&mut self, q: [u32; 4]) {
        self.face(q[0], q[1], q[2]);
        self.face(q[0], q[2], q[3]);
    }
    /// A sheet over (u, v) at the columns `us` and rows `vs`, facing `out`.
    pub fn sheet(&mut self, us: &[f64], vs: &[f64], out: DVec3, m: Mat, f: impl Fn(f64, f64) -> DVec3) {
        self.sheet_by(us, vs, |_| out, m, f)
    }
    pub fn sheet_by(&mut self, us: &[f64], vs: &[f64], out: impl Fn(DVec3) -> DVec3, m: Mat, f: impl Fn(f64, f64) -> DVec3) {
        let (eu, ev) = ((us[us.len() - 1] - us[0]) * 1e-3, (vs[vs.len() - 1] - vs[0]) * 1e-3);
        let first = self.pos.len() as u32;
        for &v in vs {
            for &u in us {
                let p = f(u, v);
                let n = (f(u + eu, v) - f(u - eu, v)).cross(f(u, v + ev) - f(u, v - ev)).normalize_or_zero();
                let o = out(p);
                let n = if n == DVec3::ZERO { o } else if n.dot(o) < 0.0 { -n } else { n };
                self.vert(p, n, m);
            }
        }
        let w = us.len() as u32;
        for j in 0..vs.len() as u32 - 1 {
            for i in 0..w - 1 {
                self.quad([first + j * w + i, first + j * w + i + 1, first + (j + 1) * w + i + 1, first + (j + 1) * w + i]);
            }
        }
    }
    /// A block with rounded corners: a cube pushed towards a ball (`k` 0: a box, 1: an ellipsoid), `n` faces along a side.
    #[allow(clippy::too_many_arguments)]
    pub fn lump(&mut self, c: DVec3, h: DVec3, turn: glam::DMat3, k: f64, n: usize, m: Mat, bend: impl Fn(DVec3) -> DVec3) {
        let n = if self.plain { n.div_ceil(3).max(2) } else { n };
        // a superellipsoid, |x|^e + |y|^e + |z|^e = 1
        let e = 2.0 / k.clamp(0.08, 1.0);
        let at = |d: DVec3| {
            let l = (d.x.abs().powf(e) + d.y.abs().powf(e) + d.z.abs().powf(e)).powf(1.0 / e);
            d / l
        };
        let g: Vec<f64> = grid(n);
        for ax in 0..3 {
            for s in [-1.0, 1.0] {
                let first = self.pos.len() as u32;
                for &b in &g {
                    for &a in &g {
                        let mut d = DVec3::ZERO;
                        d[ax] = s;
                        d[(ax + 1) % 3] = a;
                        d[(ax + 2) % 3] = b;
                        let q = at(d);
                        let nn = DVec3::new(q.x.abs().powf(e - 1.0) * q.x.signum() / h.x, q.y.abs().powf(e - 1.0) * q.y.signum() / h.y, q.z.abs().powf(e - 1.0) * q.z.signum() / h.z);
                        self.vert(c + turn * bend(q * h), turn * nn, m);
                    }
                }
                let w = g.len() as u32;
                for j in 0..w - 1 {
                    for i in 0..w - 1 {
                        self.quad([first + j * w + i, first + j * w + i + 1, first + (j + 1) * w + i + 1, first + (j + 1) * w + i]);
                    }
                }
            }
        }
        fn grid(n: usize) -> Vec<f64> {
            // (closer together at the rounded edges)
            (0..=n).map(|i| (std::f64::consts::FRAC_PI_4 * (2.0 * i as f64 / n as f64 - 1.0)).tan()).map(|t| t.signum() * t.abs().powf(0.6)).collect()
        }
    }
    /// A round bar along a line of points.
    pub fn bar(&mut self, line: &[DVec3], r: f64, n: usize, m: Mat) {
        let n = if self.plain { n.min(4) } else { n };
        let mut rings = vec![];
        for (i, &p) in line.iter().enumerate() {
            let d = (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).normalize_or(DVec3::Y);
            let a = d.cross(if d.z.abs() < 0.9 { DVec3::Z } else { DVec3::X }).normalize();
            let b = d.cross(a);
            let ring: Vec<u32> = (0..=n)
                .map(|k| {
                    let t = std::f64::consts::TAU * k as f64 / n as f64;
                    let o = a * t.cos() + b * t.sin();
                    self.vert(p + o * r, o, m)
                })
                .collect();
            rings.push(ring);
        }
        for w in rings.windows(2) {
            for k in 0..n {
                self.quad([w[0][k], w[0][k + 1], w[1][k + 1], w[1][k]]);
            }
        }
    }
    /// The other side of the car: everything again with left and right swapped.
    pub fn mirrored(&self, name: &str, mat: impl Fn(Mat) -> Mat) -> Piece {
        let flip = |v: &DVec3| DVec3::new(-v.x, v.y, v.z);
        Piece {
            name: name.into(),
            on: self.on.clone(),
            pos: self.pos.iter().map(flip).collect(),
            nor: self.nor.iter().map(flip).collect(),
            // (a number plate reads on across the middle; marks on the paint are not the same on both sides)
            uv: self.uv.iter().zip(&self.mat).map(|(u, m)| if m.id == M_CAR && m.layer == finish::PLATE { [1.0 - u[0], u[1]] } else { [u[0] + 40.0, u[1]] }).collect(),
            mat: self.mat.iter().map(|m| mat(*m)).collect(),
            idx: self.idx.chunks_exact(3).flat_map(|t| [t[0], t[2], t[1]]).collect(),
            breaks: self.breaks.clone(),
            turns: self.turns.map(|(p, a)| (flip(&p), flip(&a))),
            plain: self.plain,
        }
    }
    pub fn add(&mut self, o: &Piece) {
        let first = self.pos.len();
        self.pos.extend(&o.pos);
        self.nor.extend(&o.nor);
        self.uv.extend(&o.uv);
        self.mat.extend(&o.mat);
        self.idx.extend(o.idx.iter().map(|i| i + first as u32));
        self.breaks.extend(o.breaks.iter().map(|(g, r)| (g.clone(), r.start + first..r.end + first)));
    }
    /// The vertices added since `from` belong to this deform group.
    pub fn breaks(&mut self, group: &str, from: usize) {
        self.breaks.push((group.into(), from..self.pos.len()));
    }
    pub fn plain(at: At) -> [f32; 2] {
        [(at.p.y + at.p.x * 0.37) as f32, at.p.z as f32]
    }
}
