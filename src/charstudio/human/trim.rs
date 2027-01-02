//! What a tailor adds to hung cloth: the thickness of its edges, collars, hoods, lapels, pockets, plackets, buttons,
//! belts and ties. Flat pieces are cut on the garment's own pattern (cut.rs `chart`) and laid on its folds.

use super::cut::{self, Cv, Zone};
use super::rig::W;
use super::tailor::{Made, Sheet};
use super::wear::Wardrobe;
use glam::{Vec2, Vec3};
use std::collections::HashMap;

/// A small piece of its own: vertices with uvs in decimetres of cloth.
#[derive(Clone, Default)]
pub struct Bit {
    pub pos: Vec<Vec3>,
    pub uv: Vec<[f32; 2]>,
    pub ws: Vec<W>,
    pub r: Vec<[u16; 3]>,
    pub rw: Vec<[f32; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub occl: Vec<f32>,
}

impl Bit {
    pub fn add(&mut self, o: Bit) {
        let n = self.pos.len() as u32;
        self.pos.extend(o.pos);
        self.uv.extend(o.uv);
        self.ws.extend(o.ws);
        self.r.extend(o.r);
        self.rw.extend(o.rw);
        self.occl.extend(o.occl);
        self.tris.extend(o.tris.iter().map(|t| t.map(|i| i + n)));
    }
    /// Every triangle once more the other way round (cloth seen from both sides), a little inside.
    pub fn push(&mut self, p: Vec3, uv: [f32; 2], at: &Spot, occl: f32) -> u32 {
        self.pos.push(p);
        self.uv.push(uv);
        self.ws.push(at.w);
        self.r.push(at.r);
        self.rw.push(at.rw);
        self.occl.push(occl);
        self.pos.len() as u32 - 1
    }
}

/// A place on a garment.
#[derive(Clone, Copy)]
pub struct Spot {
    pub p: Vec3,
    pub n: Vec3,
    pub w: W,
    pub r: [u16; 3],
    pub rw: [f32; 3],
}

/// A hung garment laid flat: finds the place on it that a place on the pattern went to.
pub struct Flat<'a> {
    m: &'a Made,
    nrm: Vec<Vec3>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    tris: Vec<([u32; 3], [Vec2; 3])>,
}
const CELL: f32 = 0.35;

impl<'a> Flat<'a> {
    /// `zone`: what a triangle's pattern piece is taken for (None: not of interest).
    pub fn new(m: &'a Made, zone: impl Fn(Zone, Vec3) -> Option<Zone>) -> Flat<'a> {
        let c = &m.cloth;
        let mut f = Flat { m, nrm: c.normals(), grid: HashMap::new(), tris: vec![] };
        for t in &c.tris {
            let mid = (c.v[t[0] as usize].b + c.v[t[1] as usize].b + c.v[t[2] as usize].b) / 3.0;
            let Some(z) = zone(c.zone(t), mid) else { continue };
            let side = cut::chart_side(z, mid);
            let q = t.map(|i| Vec2::from(cut::chart(z, &c.v[i as usize], side)));
            let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
            let id = f.tris.len() as u32;
            f.tris.push((*t, q));
            for x in (lo.x / CELL).floor() as i32..=(hi.x / CELL).floor() as i32 {
                for y in (lo.y / CELL).floor() as i32..=(hi.y / CELL).floor() as i32 {
                    f.grid.entry((x, y)).or_default().push(id);
                }
            }
        }
        f
    }

    /// The place at `q`, or the nearest one on the same piece (a pocket's corner past a seam).
    pub fn at(&self, q: Vec2) -> Option<Spot> {
        let c = ((q.x / CELL).floor() as i32, (q.y / CELL).floor() as i32);
        let mut best: Option<(f32, u32, Vec3)> = None;
        for r in 0..4i32 {
            for x in -r..=r {
                for y in -r..=r {
                    if x.abs().max(y.abs()) != r {
                        continue;
                    }
                    for &i in self.grid.get(&(c.0 + x, c.1 + y)).map_or(&[][..], |v| v) {
                        let t = self.tris[i as usize].1;
                        let area = (t[1] - t[0]).perp_dot(t[2] - t[0]);
                        if area.abs() < 1e-9 {
                            continue;
                        }
                        let a = (t[1] - q).perp_dot(t[2] - q) / area;
                        let b = (t[2] - q).perp_dot(t[0] - q) / area;
                        let w = Vec3::new(a, b, 1.0 - a - b);
                        let k = w.max(Vec3::ZERO);
                        let k = k / (k.x + k.y + k.z);
                        let d = (t[0] * k.x + t[1] * k.y + t[2] * k.z - q).length_squared();
                        if best.is_none_or(|b| d < b.0 - 1e-9) {
                            best = Some((d, i, k));
                        }
                    }
                }
            }
            if best.is_some_and(|b| b.0 < 1e-6 || r > 0) {
                break;
            }
        }
        let (d, i, k) = best?;
        if d > 0.6 {
            return None;
        }
        Some(spot(self.m, &self.nrm, self.tris[i as usize].0, k))
    }

    /// The same for a narrow band (a tie, a strap, tape): `wide(t)` metres across however the cloth under it swells.
    pub fn band(&self, nu: usize, nv: usize, map: impl Fn(f32, f32) -> [f32; 2], high: impl Fn(f32, f32) -> f32, wide: impl Fn(f32) -> f32) -> Bit {
        let mut b = self.patch(nu, nv, map, high);
        // (its rows, in the order `patch` lays them: an upper vertex, and one below it along the edges)
        let row: usize = (0..=nu).map(|i| 1 + (i == 0 || i == nu) as usize).sum();
        let (first, whole) = (2 * (nu + 1), 4 * (nu + 1) + (nv - 1) * row);
        if b.pos.len() != whole {
            return b;
        }
        for j in 0..=nv {
            let from = if j == 0 { 0 } else { first + (j - 1) * row };
            let of: Vec<(usize, f32)> = if j == 0 || j == nv {
                (0..=nu).flat_map(|i| [(from + 2 * i, i), (from + 2 * i + 1, i)]).map(|(k, i)| (k, i as f32 / nu as f32 - 0.5)).collect()
            } else {
                let mut k = from;
                let mut of = vec![];
                for i in 0..=nu {
                    for _ in 0..1 + (i == 0 || i == nu) as usize {
                        of.push((k, i as f32 / nu as f32 - 0.5));
                        k += 1;
                    }
                }
                of
            };
            let m = of.iter().map(|x| b.pos[x.0]).sum::<Vec3>() / of.len() as f32;
            let across = of.iter().map(|&(k, s)| (b.pos[k] - m) * s).sum::<Vec3>().normalize_or_zero();
            for (k, s) in of {
                let p = b.pos[k];
                b.pos[k] = p + across * (s * wide(j as f32 / nv as f32) - (p - m).dot(across));
            }
        }
        b
    }

    /// A strap pulled taut from the front over a shoulder to the back, where `line` (of the base shape) is 0, as far as
    /// `keep` says: in order round the height `turn` of the base shape, `n` rows, `wide` metres across, its face `high` metres off the cloth.
    pub fn strap(&self, line: impl Fn(Vec3) -> f32, keep: impl Fn(Vec3) -> bool, turn: f32, n: usize, wide: f32, high: f32) -> Bit {
        let mut b = Bit::default();
        let c = &self.m.cloth;
        // every edge of the cloth the line crosses, in order round the shoulder
        let mut on: Vec<(f32, Spot)> = vec![];
        for (t, _) in &self.tris {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let (p, q) = (c.v[t[i] as usize].b, c.v[t[j] as usize].b);
                let (f, g) = (line(p), line(q));
                if (f < 0.0) == (g < 0.0) {
                    continue;
                }
                let k = f / (f - g);
                let at = p.lerp(q, k);
                if keep(at) {
                    let mut w = Vec3::ZERO;
                    (w[i], w[j]) = (1.0 - k, k);
                    on.push((-at.z.atan2(at.y - turn), spot(self.m, &self.nrm, *t, w)));
                }
            }
        }
        if on.len() < 8 {
            return b;
        }
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut far = vec![0.0f32; on.len()];
        for i in 1..on.len() {
            far[i] = far[i - 1] + on[i].1.p.distance(on[i - 1].1.p);
        }
        let all = far[on.len() - 1];
        let rows: Vec<Spot> = (0..=n)
            .map(|j| {
                let x = all * j as f32 / n as f32;
                let k = far.partition_point(|f| *f < x).clamp(1, on.len() - 1);
                let u = ((x - far[k - 1]) / (far[k] - far[k - 1]).max(1e-6)).clamp(0.0, 1.0);
                let (p, q) = (&on[k - 1].1, &on[k].1);
                Spot { p: p.p.lerp(q.p, u), n: p.n.lerp(q.n, u).normalize_or(Vec3::Y), ..if u < 0.5 { *p } else { *q } }
            })
            .collect();
        let mut p: Vec<Vec3> = rows.iter().map(|s| s.p).collect();
        let mut up: Vec<Vec3> = rows.iter().map(|s| s.n).collect();
        // (a long strap is drawn straighter: it follows its own pull, not the corners of the cloth, where it had kinks)
        for _ in 0..if n > 30 { 34 } else { 5 } {
            let (q, u) = (p.clone(), up.clone());
            for j in 1..n {
                // (it spans hollows and lies on what is higher)
                let m = (q[j - 1] + q[j + 1]) * 0.5;
                let at = q[j].lerp(m, 0.6);
                p[j] = at + rows[j].n * (rows[j].p - at).dot(rows[j].n).max(0.0);
                up[j] = (u[j - 1] + u[j] * 2.0 + u[j + 1]).normalize_or(u[j]);
            }
        }
        for j in 0..=n {
            let along = (p[(j + 1).min(n)] - p[j.max(1) - 1]).normalize_or(Vec3::Y);
            let side = along.cross(up[j]).normalize_or(Vec3::X);
            let nrm = side.cross(along);
            let q = |x: f32| [x * wide * 10.0, all * 10.0 * j as f32 / n as f32];
            // (close by, a row of stitches in a groove along either edge: without them it was a band of plain colour)
            const PLAIN: [(f32, f32, f32); 5] = [(-0.5, -1.0, 0.55), (-0.5, 0.0, 1.0), (0.0, 0.0008, 1.0), (0.5, 0.0, 1.0), (0.5, -1.0, 0.55)];
            const SEWN: [(f32, f32, f32); 13] = [
                (-0.5, -1.0, 0.45), (-0.5, -0.0008, 0.80), (-0.46, 0.0002, 1.0), (-0.41, 0.0002, 0.90), (-0.375, -0.0007, 0.28), (-0.34, 0.0003, 0.90), (0.0, 0.0010, 1.0),
                (0.34, 0.0003, 0.90), (0.375, -0.0007, 0.28), (0.41, 0.0002, 0.90), (0.46, 0.0002, 1.0), (0.5, -0.0008, 0.80), (0.5, -1.0, 0.45),
            ];
            for &(x, h, o) in if n > 30 { &SEWN[..] } else { &PLAIN[..] } {
                let h = if h < -0.5 { -0.0015 } else { high + h };
                b.push(p[j] + side * (x * wide) + nrm * h, q(x), &rows[j], o);
            }
        }
        for j in 0..n as u32 {
            let row = if n > 30 { 13 } else { 5 };
            for k in 0..row - 1 {
                let (a, c) = (j * row + k, (j + 1) * row + k);
                b.tris.extend([[a, a + 1, c + 1], [a, c + 1, c]]);
            }
        }
        b
    }

    /// A flat piece sewn on: `map(s, t)` (0..1 across and down) gives places on the pattern, `high(s, t)` how far its
    /// face stands off the cloth (metres).
    pub fn patch(&self, nu: usize, nv: usize, map: impl Fn(f32, f32) -> [f32; 2], high: impl Fn(f32, f32) -> f32) -> Bit {
        let mut b = Bit::default();
        let mut id = vec![u32::MAX; (nu + 1) * (nv + 1)];
        let mut low = vec![u32::MAX; (nu + 1) * (nv + 1)];
        for j in 0..=nv {
            for i in 0..=nu {
                let (s, t) = (i as f32 / nu as f32, j as f32 / nv as f32);
                let q = map(s, t);
                let Some(at) = self.at(Vec2::from(q)) else { continue };
                let k = j * (nu + 1) + i;
                id[k] = b.push(at.p + at.n * high(s, t), q, &at, 1.0);
                if i == 0 || j == 0 || i == nu || j == nv {
                    low[k] = b.push(at.p - at.n * 0.0015, q, &at, 0.55);
                }
            }
        }
        // (folds of the cloth between the corners of a cell lift it)
        let mut lift = vec![0.0f32; id.len()];
        for j in 0..nv {
            for i in 0..nu {
                let k = [j * (nu + 1) + i, j * (nu + 1) + i + 1, (j + 1) * (nu + 1) + i, (j + 1) * (nu + 1) + i + 1];
                if k.iter().any(|&k| id[k] == u32::MAX) {
                    continue;
                }
                // (and along its first edge, which is seen: where a fold swallows it the edge looks torn)
                let edge = [(0.0f32, 0.2f32), (0.0, 0.4), (0.0, 0.6), (0.0, 0.8)];
                for (fs, ft) in [(0.5f32, 0.5f32), (0.25, 0.3), (0.75, 0.3), (0.3, 0.75), (0.7, 0.75)].into_iter().chain(edge.into_iter().filter(|_| i == 0)) {
                    let (s, t) = ((i as f32 + fs) / nu as f32, (j as f32 + ft) / nv as f32);
                    let Some(at) = self.at(Vec2::from(map(s, t))) else { continue };
                    let p = |n: usize| b.pos[id[k[n]] as usize];
                    let flat = p(0).lerp(p(1), fs).lerp(p(2).lerp(p(3), fs), ft);
                    let up = (at.p + at.n * (high(s, t) * if fs == 0.0 { 0.8 } else { 0.4 }) - flat).dot(at.n);
                    k.iter().for_each(|&k| lift[k] = lift[k].max(up.min(0.01)));
                }
            }
        }
        for (k, up) in lift.iter().enumerate().filter(|x| *x.1 > 0.0) {
            let (i, j) = (k % (nu + 1), k / (nu + 1));
            if let Some(at) = self.at(Vec2::from(map(i as f32 / nu as f32, j as f32 / nv as f32))) {
                b.pos[id[k] as usize] += at.n * *up;
            }
        }
        // (which way round the map runs)
        let e = |s: f32, t: f32| Vec2::from(map(s, t));
        let flip = (e(0.55, 0.5) - e(0.45, 0.5)).perp_dot(e(0.5, 0.55) - e(0.5, 0.45)) > 0.0;
        let mut quad = |a: u32, c: u32, d: u32, e: u32| {
            if [a, c, d, e].contains(&u32::MAX) {
                return;
            }
            // (corners: a c on the top row, d e below)
            b.tris.extend(if flip { [[a, c, e], [a, e, d]] } else { [[a, e, c], [a, d, e]] });
        };
        let n = nu + 1;
        for j in 0..nv {
            for i in 0..nu {
                quad(id[j * n + i], id[j * n + i + 1], id[(j + 1) * n + i], id[(j + 1) * n + i + 1]);
            }
        }
        for i in 0..nu {
            quad(low[i], low[i + 1], id[i], id[i + 1]);
            quad(id[nv * n + i], id[nv * n + i + 1], low[nv * n + i], low[nv * n + i + 1]);
        }
        for j in 0..nv {
            quad(low[j * n], id[j * n], low[(j + 1) * n], id[(j + 1) * n]);
            quad(id[j * n + nu], low[j * n + nu], id[(j + 1) * n + nu], low[(j + 1) * n + nu]);
        }
        b
    }

    /// A button of radius `r` metres.
    pub fn button(&self, q: [f32; 2], r: f32, n: usize) -> Bit {
        let mut b = Bit::default();
        let Some(at) = self.at(Vec2::from(q)) else { return b };
        let x = at.n.cross(Vec3::Y).normalize_or(Vec3::X);
        let y = x.cross(at.n);
        // (it lies on the cloth all round: where a fold rose beside it, half of it was sunk in)
        let round = (0..8).filter_map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            self.at(Vec2::from(q) + Vec2::new(c, s) * r * 10.0).map(|p| (p.p - at.p).dot(at.n))
        });
        let up = round.fold(0.0, f32::max).min(0.004);
        let at = Spot { p: at.p + at.n * up, ..at };
        // (a dished face with a raised rim)
        let rings = [(1.0, 0.0004), (1.0, 0.0022), (0.82, 0.0030), (0.62, 0.0021)];
        // (round counts for more than the dish in it)
        let rings = if n > 14 { &rings[..] } else { &rings[..3] };
        for (k, (s, h)) in rings.iter().enumerate() {
            for i in 0..n {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                b.push(at.p + (x * a.cos() + y * a.sin()) * r * *s + at.n * (*h * r / 0.0055 + 0.001), [a.cos() * 0.03, a.sin() * 0.03 + k as f32 * 0.001], &at, if k == 0 { 0.6 } else { 1.0 });
            }
        }
        let mid = b.push(at.p + at.n * (0.0021 * r / 0.0055 + 0.001), [0.0, 0.0], &at, 0.9);
        let m = n as u32;
        for i in 0..m {
            let j = (i + 1) % m;
            for k in 0..rings.len() as u32 - 1 {
                let (a, c) = (k * m, (k + 1) * m);
                b.tris.extend([[a + i, c + j, a + j], [a + i, c + i, c + j]]);
            }
            b.tris.push([mid - m + i, mid, mid - m + j]);
        }
        // (x, y, n is left-handed: turned here)
        b.tris.iter_mut().for_each(|t| t.swap(1, 2));
        if (b.pos[1] - b.pos[0]).cross(b.pos[n + 1] - b.pos[0]).dot(b.pos[0] - at.p) < 0.0 {
            b.tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        b
    }
}

fn bound(m: &Made, i: usize) -> ([u16; 3], [f32; 3]) {
    match &m.touch[i] {
        Some(t) => (t.r.map(|x| x as u16), t.w),
        None => (m.cloth.v[i].r, m.cloth.v[i].w),
    }
}

/// A long sleeve ends in a ring, square to the arm. (It ends where the back of the hand rises: hung there, its edge
/// crumples into splinters, and turned in it looks torn.) `sleeve`: how long it is (base, along the arm).
pub fn cuffs(m: &mut Made, sleeve: f32) {
    /// how far up the sleeve (dm) the cloth is moved, and where the ring is taken from that it takes the shape of
    const UP: f32 = 0.45;
    let v = &mut m.cloth.v;
    for sg in [1.0f32, -1.0] {
        // (each corner's way up from the edge, and its place round the arm)
        let own: Vec<(usize, f32, f32)> = v.iter().enumerate().filter(|(_, v)| v.b.x * sg > 0.0 && cut::arm(v.b) > 0.0).map(|(i, v)| (i, cut::arm_at(v.b))).map(|(i, (t, a))| (i, sleeve - t, a)).collect();
        let mid = |v: &[Cv], from: f32, to: f32| {
            let l: Vec<Vec3> = own.iter().filter(|o| o.1 >= from && o.1 < to).map(|o| v[o.0].p).collect();
            (l.len() >= 6).then(|| l.iter().sum::<Vec3>() / l.len() as f32)
        };
        let (Some(edge), Some(far)) = (mid(v, -0.2, 0.06), mid(v, 0.9, 1.3)) else { continue };
        let along = (edge - far).normalize_or(Vec3::NEG_Y);
        // (metres to a decimetre of the pattern)
        let scale = ((edge - far).length() / 1.1).max(1e-3);
        let x = along.any_orthonormal_vector();
        let y = along.cross(x);
        // where a corner lies: along the arm, round it, how far out
        let at = |p: Vec3| {
            let d = p - far;
            (d.dot(along), d.dot(y).atan2(d.dot(x)), (d - along * d.dot(along)).length())
        };
        let ring: Vec<(f32, f32, f32, f32)> = own.iter().filter(|o| (0.25..0.75).contains(&o.1)).map(|o| at(v[o.0].p)).zip(own.iter().filter(|o| (0.25..0.75).contains(&o.1))).map(|(q, o)| (q.0, q.1, q.2, o.2)).collect();
        if ring.len() < 8 {
            continue;
        }
        // how the angles of the pattern lie to those here (one arm runs the other way round)
        let turn = |s: f32| ring.iter().map(|q| Vec2::from_angle(q.1 - s * q.3)).sum::<Vec2>();
        let s = if turn(1.0).length() > turn(-1.0).length() { 1.0 } else { -1.0 };
        let off = turn(s).to_angle();
        // the shape: a circle a little off the middle, a little oval
        let n = ring.len() as f32;
        let part = |k: f32| ring.iter().map(|q| Vec2::from_angle(q.1 * k) * q.2).sum::<Vec2>() / n * if k > 0.0 { 2.0 } else { 1.0 };
        let (r0, c1, c2) = (part(0.0).x, part(1.0), part(2.0));
        let shape = |a: f32| (r0 + 0.6 * c1.dot(Vec2::from_angle(a)) + c2.dot(Vec2::from_angle(2.0 * a))).clamp(r0 * 0.75, r0 * 1.3);
        let mut last: Vec<(f32, f32)> = own.iter().filter(|o| o.1 < 0.06).map(|o| at(v[o.0].p)).map(|q| (q.0, q.2 / shape(q.1))).collect();
        if last.len() < 6 {
            continue;
        }
        let half = last.len() / 2;
        last.sort_by(|a, b| a.0.total_cmp(&b.0));
        let end = last[half].0;
        last.sort_by(|a, b| a.1.total_cmp(&b.1));
        // (buttoned: no wider than leaves a finger's room round the wrist, or one looks past the hand into the sleeve)
        let wide = last[half].1.clamp(0.95, 1.2).min((0.33 * scale / r0).max(0.55));
        for &(i, up, a) in own.iter().filter(|o| o.1 < UP) {
            let k = 1.0 - (up.max(0.0) / UP).powi(2);
            let a = s * a + off;
            let r = shape(a) * (1.0 + (wide - 1.0) * k);
            let to = far + along * (end - up.max(0.0) * scale) + (x * a.cos() + y * a.sin()) * r;
            v[i].p = v[i].p.lerp(to, k);
        }
    }
}

/// Turn every open edge in: the cloth's thickness shows, and a hem's depth of its inside. `open`: its hanging part is
/// drawn from inside as well (the inside of what hangs open, mod.rs), so nothing is turned in there: in a skirt that
/// swings, that strip came out through the front in dark and pale splinters.
pub fn hem(m: &mut Made, thick: f32, deep: f32, open: bool) {
    let c = &mut m.cloth;
    let nrm = c.normals();
    let near = c.near();
    let loops = c.loops();
    let mut edge = vec![false; c.v.len()];
    loops.iter().flatten().for_each(|&i| edge[i as usize] = true);
    // (seen from afar the turned edge is one strip)
    let turns: Vec<(f32, f32)> = if deep < 0.012 { vec![(1.0, deep)] } else { vec![(0.45, -0.0006), (1.0, 0.0008), (1.15, deep)] };
    for l in loops {
        let n = l.len();
        let mut rows: Vec<Vec<u32>> = vec![vec![]; turns.len()];
        let middle = l.iter().map(|&i| c.v[i as usize].p).sum::<Vec3>() / n.max(1) as f32;
        for &i in &l {
            let i = i as usize;
            let v = c.v[i];
            // into the cloth, from the edge
            let mut d = Vec3::ZERO;
            let mut db = Vec3::ZERO;
            let mut k = 0.0;
            for &j in near[i].iter().filter(|&&j| !edge[j as usize]) {
                d += c.v[j as usize].p - v.p;
                db += c.v[j as usize].b - v.b;
                k += 1.0;
            }
            if k == 0.0 {
                for &j in &near[i] {
                    d += c.v[j as usize].p - v.p;
                    k += 1.0;
                }
            }
            let len = (d / f32::max(k, 1.0)).length().max(1e-5);
            // (a metre of cloth is about ten of the base's: where the ways in cancel out, `len` says nothing)
            let (d, db) = (d / f32::max(k, 1.0) / len, (db / f32::max(k, 1.0) / len).clamp_length_max(16.0));
            // (where the edge has rolled under by itself, or is crumpled, it is turned already: a strip laid in from there
            // faces the wrong way and stood through the sleeve in splinters)
            let rolled = nrm[i].dot((v.p - middle).normalize_or_zero()) < -0.3 || len < 0.0025 || near[i].iter().any(|&j| nrm[j as usize].dot(nrm[i]) < 0.0);
            for (r, &(down, into)) in turns.iter().enumerate() {
                let (down, into) = if rolled { (0.0, 0.0) } else if open && v.hang > 0.8 { (down.min(1.0), into.min(0.0008)) } else { (down, into) };
                let mut q = Cv { p: v.p - nrm[i] * (thick * down) + d * into, b: v.b + db * into.max(0.0), ..v };
                if into > 0.002 {
                    // (what is turned in stays under the cloth where that bends away: in the hollow at a collar bone)
                    let mut round: Vec<u32> = near[i].iter().flat_map(|&j| near[j as usize].iter().copied()).collect();
                    round.sort_by(|&a, &b| (c.v[a as usize].p - q.p).length_squared().total_cmp(&(c.v[b as usize].p - q.p).length_squared()));
                    round.dedup();
                    for &j in round.iter().take(4) {
                        let up = (q.p - c.v[j as usize].p).dot(nrm[j as usize]) + thick * down;
                        q.p -= nrm[j as usize] * up.max(0.0);
                    }
                }
                c.v.push(q);
                m.ws.push(m.ws[i]);
                m.touch.push(m.touch[i]);
                rows[r].push(c.v.len() as u32 - 1);
            }
        }
        for k in 0..n {
            let j = (k + 1) % n;
            // (a run cut open by a seam's twin vertices is two edges in one place: nothing between them)
            let mut top = (l[k], l[j]);
            for r in &rows {
                let (a, b) = (r[k], r[j]);
                // (nor where nothing is turned in)
                let same = |i: u32, j: u32| c.v[i as usize].p == c.v[j as usize].p;
                if !(same(top.0, a) && same(top.1, b)) {
                    c.tris.extend([[top.1, top.0, a], [top.1, a, b]]);
                }
                top = (a, b);
            }
        }
    }
}

/// A strip that stands up round the neckline and may fall over again: collars, ribbed necks, polo necks, hoods, scarves.
#[derive(Clone, Copy, Debug)]
pub struct Collar {
    /// height of the stand at the back and in front, length of the fall there (dm)
    pub stand: [f32; 2],
    pub fall: [f32; 2],
    /// how far its ends stay apart in front (radians from the middle; 0: closed all round)
    pub open: f32,
    /// how far the ends of the fall turn out sideways (dm)
    pub spread: f32,
    /// thickness and how much the fold is puffed out (metres)
    pub thick: f32,
    pub puff: f32,
    /// how steeply the fall comes down (0 flat out .. 1 straight down)
    pub steep: f32,
    /// a hood lying on the back: the fall draws together towards its lower edge
    pub hood: bool,
}

/// Where the neckline runs, by the turn round the neck (0 in front): places on it, evenly spaced.
fn neckline(m: &Made, neck: [f32; 3], open: f32, n: usize) -> Vec<(f32, Spot)> {
    let c = &m.cloth;
    let mut ring: Vec<(f32, u32)> = c
        .loops()
        .iter()
        .filter(|l| l.iter().filter(|&&i| super::tailor::neck_field(c.v[i as usize].b, neck).abs() < 0.03).count() * 5 > l.len() || l.len() > 30)
        .flatten()
        .filter(|&&i| super::tailor::neck_field(c.v[i as usize].b, neck).abs() < 0.03 && c.v[i as usize].b.y > 3.0)
        .map(|&i| {
            let b = c.v[i as usize].b;
            (b.x.atan2(b.z - 0.12), i)
        })
        .collect();
    if ring.len() < 6 {
        return vec![];
    }
    ring.sort_by(|a, b| a.0.total_cmp(&b.0));
    ring.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4);
    let nrm = c.normals();
    let closed = open <= 0.0;
    // (a collar ends where the fronts it is sewn to end: further on, its stand hung in the gap between them as a dark block)
    let ends = if closed {
        [0.0; 2]
    } else {
        [ring.iter().map(|x| x.0).find(|a| *a > 0.0), ring.iter().rev().map(|x| -x.0).find(|a| *a > 0.0)].map(|a| a.filter(|a| *a < 0.8).map_or(open, |a| open.max(a + 0.004)))
    };
    (0..=n)
        .map(|k| {
            // (from the left of the front, round the back, to its right)
            let a = ends[0] + (std::f32::consts::TAU - ends[0] - ends[1]) * k as f32 / n as f32;
            let a = if closed && k == n { 0.0 } else { a };
            let a = if a > std::f32::consts::PI { a - std::f32::consts::TAU } else { a };
            let j = ring.partition_point(|x| x.0 < a);
            let (x, y) = (ring[(j + ring.len() - 1) % ring.len()], ring[j % ring.len()]);
            let gap = (y.0 - x.0).rem_euclid(std::f32::consts::TAU).max(1e-5);
            let t = ((a - x.0).rem_euclid(std::f32::consts::TAU) / gap).clamp(0.0, 1.0);
            let (i, j) = (x.1 as usize, y.1 as usize);
            let mut w = W::default();
            w.mix(&m.ws[i], 1.0 - t);
            w.mix(&m.ws[j], t);
            let (r, rw) = bound(m, if t < 0.5 { i } else { j });
            (a, Spot { p: c.v[i].p.lerp(c.v[j].p, t), n: nrm[i].lerp(nrm[j], t).normalize_or(Vec3::Y), w: w.limited(), r, rw })
        })
        .collect()
}

pub fn collar(ward: &Wardrobe, m: &Made, neck: [f32; 3], k: &Collar, cols: usize) -> Bit {
    let u = ward.body.unit;
    let mut ring = neckline(m, neck, k.open, cols);
    let mut out = Bit::default();
    if ring.is_empty() {
        return out;
    }
    let edge: Vec<Vec3> = ring.iter().map(|x| x.1.p).collect();
    if k.open <= 0.0 && neck[2] == 0.0 {
        // (a round neck is round in front too: no corner where the two halves of the pattern meet)
        let n = ring.len() - 1;
        for round in 0..if cols > 24 { cols * cols / 20 } else { 6 } {
            // (out again by what the smoothing drew in)
            let g = if round % 2 == 0 { 0.5 } else { -0.52 };
            let o: Vec<Vec3> = ring.iter().map(|x| x.1.p).collect();
            for i in 0..=n {
                ring[i].1.p = o[i] * (1.0 - g) + (o[(i % n + n - 1) % n] + o[(i + 1) % n]) * 0.5 * g;
            }
        }
    }
    let up = Vec3::new(0.0, 0.95, 0.30).normalize();
    let mid = ring.iter().map(|x| x.1.p).sum::<Vec3>() / ring.len() as f32;
    // (how far a rib's foot goes down to cover the cloth's edge everywhere)
    let down = |s: &Spot| -(up - s.n * up.dot(s.n)).normalize_or_zero();
    let reach = ring.iter().zip(&edge).map(|(x, e)| (*e - x.1.p).dot(down(&x.1))).fold(0.0, f32::max).min(0.010) + 0.0045;
    let form = ward.form();
    let closed = k.open <= 0.0;
    let (rs, rf) = (3usize, if k.fall[0] + k.fall[1] > 0.0 { if cols > 24 { if k.hood { 14usize } else if k.open > 0.0 && k.thick >= 0.0025 { 5 } else { 7 } } else { 4 } } else { 0 });
    let rows = rs + if rf > 0 { rf + 1 } else { 0 };
    let mut grid: Vec<Vec<Vec3>> = vec![];
    let mut along = vec![];
    let mut run = 0.0;
    for (c, (a, s)) in ring.iter().enumerate() {
        // (a hood is all at the back: over the shoulders there is only its seam)
        let front = 1.0 - if k.hood { super::rig::sstep(1.1, 2.7, a.abs()) } else { super::rig::sstep(0.25, 1.9, a.abs()) };
        let lerp = |x: [f32; 2]| (x[0] + (x[1] - x[0]) * front) * u;
        let r = (s.p - mid).reject_from_normalized(up).normalize_or(Vec3::Z);
        // (the ends of a collar that meets lapels lie flat on them: its stand runs out there)
        let flat = if k.open > 0.5 { super::rig::sstep(k.open - 0.12, k.open + 0.85, a.abs()) } else { 1.0 };
        let (st, fl) = (lerp(k.stand) * flat, lerp(k.fall));
        // (a rib is sewn on over the cloth's edge, so that its own clean line is what shows)
        let rib = k.open <= 0.0 && neck[2] == 0.0;
        let foot = if rib { s.p + s.n * (0.0010 + k.thick * 0.5) + down(s) * reach } else { s.p - up * 0.003 - s.n * 0.001 };
        let mut col = vec![foot];
        for j in 1..=rs {
            let f = j as f32 / rs as f32;
            // (a stand leans to the neck, which is narrower than its opening)
            // (a bare rib lies nearly flat)
            let lean = if k.hood { 0.0 } else if rf == 0 && st < 0.3 * u { 0.92 * st * f } else { 0.22 * st * f };
            let mut p = s.p + up * (st * f) + r * (k.puff * (f * 3.1416).sin() * 0.6 + 0.0015 - lean) + if rib { s.n * (0.0010 + k.thick * 0.5) * (1.0 - f) } else { Vec3::ZERO };
            if rf > 0 && !k.hood && let Some(t) = form.touch(p, 1, 3) {
                // (it closes in on the neck, or on the collar under it, from the wider opening it is sewn to)
                let o: f32 = (0..3).map(|j| ward.out[t.r[j] as usize] * t.w[j]).sum();
                let over = t.d - (o + 0.004 + k.thick * 0.5);
                if over > 0.0 && t.off < 0.02 {
                    p -= t.n * (over.min(0.030) * super::rig::sstep(0.0, 1.0, f) * (1.0 - 0.35 * front));
                }
            }
            if let Some(t) = form.touch(p, 1, 2)
                && t.d < 0.002 + k.thick * 0.5
            {
                p += t.n * (0.002 + k.thick * 0.5 - t.d);
            }
            col.push(p);
        }
        if rf > 0 {
            let top = col[rs];
            let turn = 0.0022 + k.thick + k.puff;
            col.push(top + up * turn * 0.35 + r * turn * 0.8);
            let tip = (1.0 - super::rig::sstep(0.0, 0.9, a.abs() - k.open)) * k.spread * u;
            let down = (r * (1.0 - k.steep) - up * (0.35 + k.steep)).normalize();
            for j in 1..=rf {
                let f = j as f32 / rf as f32;
                let r = if k.hood { Vec3::new(r.x * 0.6, r.y, r.z).normalize_or(r) } else { r };
                let mut p = top + r * (turn * 1.5 + k.puff * (f * 3.1416).sin()) + down * (fl * f) + Vec3::X * (a.signum() * tip * f);
                if k.hood {
                    // (a bag: fullest a third of the way down, its corners rounded off)
                    let back = super::rig::sstep(1.2, 2.6, a.abs());
                    p.x = mid.x + (p.x - mid.x) * (1.0 + 0.25 * (f * 3.1416).sin() - 0.45 * f * f * back);
                    p.y += (1.0 - back) * f * 0.25 * u + (a * 5.0).cos() * 0.004 * f;
                }
                // it lies on the shoulders and the chest, not in them
                if let Some(t) = form.touch(p, 1, 2) {
                    let o: f32 = (0..3).map(|j| ward.out[t.r[j] as usize] * t.w[j]).sum();
                    let want = o + 0.0025 + k.thick * 0.5 + k.puff * (f * 3.1416).sin() * 0.7;
                    if t.d < want {
                        p += t.n * (want - t.d);
                    }
                }
                col.push(p);
            }
        }
        if c > 0 {
            run += (s.p - ring[c - 1].1.p).length() / u;
        }
        along.push(run);
        grid.push(col);
    }
    // (columns even out: what lies under a collar shows through it only softly)
    // (and so does a stand that may fall over: pushed off the neck here and drawn to it there, it would crumple)
    // (as far along the cloth however many columns there are)
    let rounds = if cols > 24 { (cols * cols / 162).max(8) } else { 2 };
    let all = (rounds / 4).max(2);
    for round in 0..rounds {
        let g = grid.clone();
        let n = g.len();
        for c in 0..n {
            for j in if rf > 0 && round >= all { 1 } else { rs + 1 }..=if round >= all && !k.hood { rs + 1 } else { rows }.min(g[c].len() - 1) {
                let (a, b) = if closed { ((c + n - 2) % (n - 1), (c + 1) % (n - 1)) } else { (c.saturating_sub(1), (c + 1).min(n - 1)) };
                if a != c && b != c {
                    grid[c][j] = g[c][j] * 0.5 + (g[a][j] + g[b][j]) * 0.25;
                }
            }
        }
    }
    if rf > 0 && !k.hood && cols > 24 {
        off_the_cloth(ward, m, &mut grid, rs + 2, closed, k.thick * 0.5 + 0.0022);
    }
    // (heavy cloth folds round, and its outline has no corners: places between the others, on a curve through them)
    let mut rs = rs;
    if rf > 0 && !closed && !k.hood && k.thick >= 0.0025 && cols > 24 {
        let last = grid.len() - 1;
        let between = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| (b + c) * 0.5625 - (a + d) * 0.0625;
        // (only where it bends: how much the fold and the lower edge turn at a column)
        let bend = |c: usize| {
            [rs, rs + rf + 1].map(|j| if c == 0 || c == last { 0.0 } else { (grid[c][j] - grid[c - 1][j]).angle_between(grid[c + 1][j] - grid[c][j]) }).into_iter().fold(0.0, f32::max)
        };
        let bent: Vec<bool> = (0..last).map(|c| bend(c).max(bend(c + 1)) > 0.28).collect();
        for c in (0..last).rev().filter(|&c| bent[c]) {
            let col = (0..grid[0].len()).map(|j| between(grid[c.saturating_sub(1)][j], grid[c][j], grid[c + 1][j], grid[(c + 2).min(last)][j])).collect();
            let (x, y) = (&ring[c].1, &ring[c + 1].1);
            let mut w = W::default();
            w.mix(&x.w, 0.5);
            w.mix(&y.w, 0.5);
            let s = Spot { p: x.p.lerp(y.p, 0.5), n: (x.n + y.n).normalize_or(x.n), w: w.limited(), ..*x };
            let a = ring[c].0;
            grid.insert(c + 1, col);
            ring.insert(c + 1, (a, s));
            along.insert(c + 1, (along[c] + along[c + 1]) * 0.5);
        }
        for col in &mut grid {
            for j in (rs - 1..=rs + 1).rev() {
                let p = between(col[j - 1], col[j], col[j + 1], col[j + 2]);
                col.insert(j + 1, p);
            }
        }
        rs += 1;
    }
    // two faces a thickness apart, joined all round
    let (n, h) = (grid.len(), grid[0].len());
    let at = |c: usize, j: usize| grid[c][j];
    let mut ids = [vec![0u32; n * h], vec![0u32; n * h]];
    for c in 0..n {
        for j in 0..h {
            let (c0, c1) = if closed { ((c + n - 2) % (n - 1), (c + 1) % (n - 1)) } else { (c.saturating_sub(1), (c + 1).min(n - 1)) };
            let du = at(c1, j) - at(c0, j);
            let dv = at(c, (j + 1).min(h - 1)) - at(c, j.saturating_sub(1));
            // (columns run to the left of the front, the back, the right: up x along points out)
            let nn = dv.cross(du).normalize_or(Vec3::Y);
            let v0: f32 = (0..j).map(|q| (at(c, q + 1) - at(c, q)).length() / u).sum();
            let deep = if j <= rs && rf > 0 { 0.5 } else { 1.0 };
            for (f, s) in [(0usize, 0.5f32), (1, -0.5)] {
                ids[f][c * h + j] = out.push(at(c, j) + nn * (k.thick * s), [along[c], v0], &ring[c].1, if (f == 0) == (j <= rs) { deep } else { 0.5 + 0.5 * deep });
            }
        }
    }
    for c in 0..n - 1 {
        for j in 0..h - 1 {
            let q = |f: usize| [ids[f][c * h + j], ids[f][(c + 1) * h + j], ids[f][c * h + j + 1], ids[f][(c + 1) * h + j + 1]];
            let [a, b, d, e] = q(0);
            out.tris.extend([[a, d, b], [b, d, e]]);
            let [a, b, d, e] = q(1);
            out.tris.extend([[a, b, d], [b, e, d]]);
        }
        let (a, b, d, e) = (ids[0][c * h + h - 1], ids[0][(c + 1) * h + h - 1], ids[1][c * h + h - 1], ids[1][(c + 1) * h + h - 1]);
        out.tris.extend([[a, d, b], [b, d, e]]);
        if closed && neck[2] == 0.0 {
            let (a, b, d, e) = (ids[0][c * h], ids[0][(c + 1) * h], ids[1][c * h], ids[1][(c + 1) * h]);
            out.tris.extend([[a, b, d], [b, e, d]]);
        }
    }
    if !closed {
        for j in 0..h - 1 {
            let (a, d, a2, d2) = (ids[0][j], ids[0][j + 1], ids[1][j], ids[1][j + 1]);
            out.tris.extend([[a, a2, d], [a2, d2, d]]);
            let o = (n - 1) * h;
            let (a, d, a2, d2) = (ids[0][o + j], ids[0][o + j + 1], ids[1][o + j], ids[1][o + j + 1]);
            out.tris.extend([[a, d, a2], [a2, d, d2]]);
        }
        if k.open < 0.05 && rf > 0 && cols > 24 {
            // (a shirt buttoned to the top: the stand laps over itself. Without it a strip of throat showed in the slit)
            // (it follows the stand one column to either side and lies inside it: a narrow strip was a tab hanging in the slit)
            let cols: Vec<[u32; 2]> = [(1usize, 0.0012f32), (0, 0.0006), (n - 1, 0.0006), (n - 2, 0.0012)]
                .map(|(c, deep)| {
                    let s = ring[c].1;
                    let r = (s.p - mid).reject_from_normalized(up).normalize_or(Vec3::Z);
                    [grid[c][rs] - up * 0.002, s.p - up * 0.005].map(|p| {
                        // (never in the skin: what lies in it is put out again over everything)
                        let mut p = p - r * (k.thick * 0.5 + deep);
                        if let Some(t) = form.touch(p, 1, 2).filter(|t| t.d < 0.0022) {
                            p += t.n * (0.0022 - t.d);
                        }
                        out.push(p, [p.x / u, p.y / u], &s, 0.9)
                    })
                })
                .to_vec();
            let front = {
                let [a, b, c] = [cols[0][0], cols[0][1], cols[3][0]].map(|i| out.pos[i as usize]);
                (b - a).cross(c - a).z > 0.0
            };
            for w in cols.windows(2) {
                let ([a, b], [c, d]) = (w[0], w[1]);
                out.tris.extend(if front { [[a, b, c], [c, b, d]] } else { [[a, c, b], [c, d, b]] });
            }
        }
    }
    out
}

/// What falls over (rows `from` on of the columns `grid`) lies on the garment it belongs to: where a fold of that comes
/// through it the collar is lifted, and its neighbours with it, half as far.
fn off_the_cloth(ward: &Wardrobe, m: &Made, grid: &mut [Vec<Vec3>], from: usize, closed: bool, room: f32) {
    const NEAR: f32 = 0.025;
    let v = &m.cloth.v;
    let low = grid.iter().flat_map(|c| &c[from..]).map(|p| p.y).fold(f32::MAX, f32::min) - NEAR;
    let mut nrm = vec![Vec3::ZERO; v.len()];
    for t in m.cloth.tris.iter().filter(|t| t.iter().any(|&i| v[i as usize].p.y > low)) {
        let [a, b, c] = t.map(|i| v[i as usize].p);
        for &i in t {
            nrm[i as usize] += (b - a).cross(c - a);
        }
    }
    let by: Vec<(Vec3, Vec3)> = v.iter().zip(&nrm).filter(|(_, n)| **n != Vec3::ZERO).map(|(v, n)| {
        // (out is the way the skin beneath looks)
        let skin: Vec3 = (0..3).map(|j| ward.nrm[v.r[j] as usize] * v.w[j]).sum();
        (v.p, n.normalize_or_zero() * if n.dot(skin) < 0.0 { -1.0 } else { 1.0 })
    }).collect();
    let (n, h) = (grid.len(), grid[0].len());
    let mut lift = vec![Vec3::ZERO; n * h];
    for c in 0..n {
        for j in from..h {
            let p = grid[c][j];
            // (the deepest of the cloth's corners round about it: the nearest alone misses a fold between two columns)
            for (q, u) in &by {
                let d = p - *q;
                if d.length_squared() > NEAR * NEAR {
                    continue;
                }
                let (off, aside) = (d.dot(*u), d.reject_from(*u).length());
                let miss = room - off;
                if off > -0.012 && aside < 0.010 && miss * miss > lift[c * h + j].length_squared() && miss > 0.0 {
                    lift[c * h + j] = *u * miss;
                }
            }
        }
    }
    let mut wide = lift.clone();
    // (no more than a fold's height, and evened out along the collar: lifted column by column it would have corners)
    for l in &mut lift {
        *l = l.clamp_length_max(0.007);
    }
    for c in 0..n {
        for j in from..h {
            let (a, b) = if closed { ((c + n - 2) % (n - 1), (c + 1) % (n - 1)) } else { (c.saturating_sub(1), (c + 1).min(n - 1)) };
            let mut up = lift[c * h + j];
            for (x, y) in [(a, j), (b, j), (c, (j + 1).min(h - 1)), (c, j.saturating_sub(1).max(from))] {
                let o = lift[x * h + y] * 0.5;
                if o.length_squared() > up.length_squared() {
                    up = o;
                }
            }
            wide[c * h + j] = up;
        }
    }
    for _ in 0..6 {
        let o = wide.clone();
        for c in 0..n {
            for j in from..h {
                let (a, b) = if closed { ((c + n - 2) % (n - 1), (c + 1) % (n - 1)) } else { (c.saturating_sub(1), (c + 1).min(n - 1)) };
                let even = (o[a * h + j] + o[b * h + j] + o[c * h + (j + 1).min(h - 1)] + o[c * h + (j - 1).max(from)]) * 0.25;
                wide[c * h + j] = if even.length_squared() > o[c * h + j].length_squared() { even } else { o[c * h + j] * 0.75 + even * 0.25 };
            }
        }
    }
    for c in 0..n {
        for j in from..h {
            grid[c][j] += wide[c * h + j];
        }
    }
}

/// Move a small piece's uvs (decimetres) to the blank part of a garment's sheet.
/// Returns which vertex each one added at the end is a copy of.
pub fn on_blank(b: &mut Bit, s: &Sheet) -> Vec<u32> {
    let (x0, y0, w, h) = s.blank;
    // (what is longer than the blank goes round it again, whole triangles at a time: a triangle that ran back over the
    // seam would hold the whole picture in one cell)
    let n = b.pos.len();
    let old = b.uv.clone();
    let mut at: HashMap<(u32, i32, i32), u32> = HashMap::new();
    let mut used = vec![false; n];
    let mut tris = std::mem::take(&mut b.tris);
    let mut from = vec![];
    for t in &mut tris {
        let q = t.map(|i| old[i as usize]);
        let c = |k: usize, w: f32| (q.iter().map(|q| q[k]).fold(f32::MAX, f32::min) / w).floor();
        let (cx, cy) = (c(0, w), c(1, h));
        *t = t.map(|i| {
            *at.entry((i, cx as i32, cy as i32)).or_insert_with(|| {
                let (k, q) = (i as usize, old[i as usize]);
                let uv = [(x0 + q[0] - cx * w) / s.w, (y0 + q[1] - cy * h) / s.h];
                if !std::mem::replace(&mut used[k], true) {
                    b.uv[k] = uv;
                    return i;
                }
                from.push(i);
                b.pos.push(b.pos[k]);
                b.uv.push(uv);
                b.ws.push(b.ws[k]);
                b.r.push(b.r[k]);
                b.rw.push(b.rw[k]);
                b.occl.push(b.occl[k]);
                b.pos.len() as u32 - 1
            })
        });
    }
    b.tris = tris;
    from
}

fn spot(m: &Made, nrm: &[Vec3], t: [u32; 3], k: Vec3) -> Spot {
    let c = &m.cloth.v;
    let mut s = Spot { p: Vec3::ZERO, n: Vec3::ZERO, w: W::default(), r: c[t[0] as usize].r, rw: c[t[0] as usize].w };
    let mut most = 0.0;
    for j in 0..3 {
        let i = t[j] as usize;
        s.p += c[i].p * k[j];
        s.n += nrm[i] * k[j];
        s.w.mix(&m.ws[i], k[j]);
        if k[j] > most {
            most = k[j];
            (s.r, s.rw) = bound(m, i);
        }
    }
    s.n = s.n.normalize_or(Vec3::Y);
    s.w = s.w.limited();
    s
}

/// Finds the place on hung cloth nearest to a place on the pattern body (where the flat view folds over: the tops of
/// the shoulders).
struct Near {
    grid: HashMap<(i32, i32, i32), Vec<u32>>,
}
impl Near {
    fn new(m: &Made) -> Near {
        let c = &m.cloth;
        let mut grid: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        for (n, t) in c.tris.iter().enumerate() {
            let q = t.map(|i| c.v[i as usize].b / CELL);
            let (lo, hi) = (q[0].min(q[1]).min(q[2]).floor().as_ivec3(), q[0].max(q[1]).max(q[2]).floor().as_ivec3());
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        grid.entry((x, y, z)).or_default().push(n as u32);
                    }
                }
            }
        }
        Near { grid }
    }
    fn at(&self, m: &Made, nrm: &[Vec3], q: Vec3) -> Option<Spot> {
        let c = &m.cloth;
        let k = (q / CELL).floor().as_ivec3();
        let mut best: Option<(f32, u32, Vec3)> = None;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    for &n in self.grid.get(&(k.x + x, k.y + y, k.z + z)).map_or(&[][..], |v| v) {
                        let t = c.tris[n as usize].map(|i| c.v[i as usize].b);
                        let w = nearest(q, t);
                        let d = (t[0] * w.x + t[1] * w.y + t[2] * w.z - q).length_squared();
                        if best.is_none_or(|b| d < b.0 - 1e-9) {
                            best = Some((d, n, w));
                        }
                    }
                }
            }
        }
        let (_, n, w) = best?;
        Some(spot(m, nrm, c.tris[n as usize], w))
    }
}

/// Barycentric place on a triangle nearest to a point.
fn nearest(p: Vec3, t: [Vec3; 3]) -> Vec3 {
    let (e, f, d) = (t[1] - t[0], t[2] - t[0], p - t[0]);
    let (a, b, c) = (e.dot(e), e.dot(f), f.dot(f));
    let (x, y) = (e.dot(d), f.dot(d));
    let det = a * c - b * b;
    if det > 1e-12 {
        let (u, v) = ((c * x - b * y) / det, (a * y - b * x) / det);
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
            return Vec3::new(1.0 - u - v, u, v);
        }
    }
    let mut best = (f32::MAX, Vec3::X);
    for k in 0..3 {
        let (i, j) = (k, (k + 1) % 3);
        let g = t[j] - t[i];
        let h = ((p - t[i]).dot(g) / g.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let l = (t[i] + g * h - p).length_squared();
        if l < best.0 {
            let mut w = [0.0; 3];
            (w[i], w[j]) = (1.0 - h, h);
            best = (l, Vec3::from(w));
        }
    }
    best.1
}

/// The seams sleeves are set in along: a narrow welt with the dark of the stitching in it. Without them a coat's shoulder
/// was one smooth ball with its sleeve.
pub fn armholes(m: &Made) -> Bit {
    let c = &m.cloth;
    let nrm = c.normals();
    let find = Near::new(m);
    let mut out = Bit::default();
    for side in [1.0f32, -1.0] {
        let mut ring: Vec<(f32, Vec3)> = c.v.iter().filter(|v| v.b.x * side > 0.0 && super::cut::arm(v.b).abs() < 2e-3).map(|v| (super::cut::arm_at(v.b).1, v.b)).collect();
        ring.sort_by(|a, b| a.0.total_cmp(&b.0));
        ring.dedup_by(|a, b| (a.1 - b.1).length_squared() < 0.06 * 0.06);
        let mut last: Option<([u32; 3], Vec3)> = None;
        let mut run = 0.0;
        for &(turn, b) in &ring {
            // (not in the pit of the arm, where nobody looks and the cloth folds over itself)
            if turn.abs() > 2.5 {
                last = None;
                continue;
            }
            let into = Vec3::new(side, if b.y < 4.2 { 0.55 } else { 0.0 }, 0.0).normalize();
            let spots: Vec<Spot> = [-0.035f32, 0.0, 0.035].iter().filter_map(|d| find.at(m, &nrm, b + into * *d)).collect();
            if spots.len() < 3 {
                last = None;
                continue;
            }
            let was = last.map_or(b, |l| l.1);
            // (a step this long is the next part of the line, not its neighbour)
            if (was - b).length() > 0.9 {
                last = None;
            }
            run += (was - b).length();
            let ids: [u32; 3] = std::array::from_fn(|k| {
                let s = &spots[k];
                // (the sleeve's side stands up a little: its edge is pressed towards the arm)
                out.push(s.p + s.n * [0.0002, 0.0007, 0.0012][k], [run, k as f32 * 0.035], s, [1.0, 0.30, 1.0][k])
            });
            if let Some((p, _)) = last {
                for k in 0..2 {
                    let (a, b1, c1, d) = (p[k], ids[k], p[k + 1], ids[k + 1]);
                    let at = |i: u32| out.pos[i as usize];
                    let same = (at(b1) - at(a)).cross(at(c1) - at(a)).dot(spots[1].n) > 0.0;
                    out.tris.extend(if same { [[a, b1, c1], [b1, d, c1]] } else { [[a, c1, b1], [b1, c1, d]] });
                }
            }
            last = Some((ids, b));
        }
    }
    out
}

/// A band laid along an open edge (an edging, the neckband of a wrap): `on` picks the edge, `wide` in dm, `high` metres.
pub fn facing(m: &Made, on: impl Fn(&Cv) -> bool, wide: impl Fn(&Cv) -> f32, steps: usize, high: f32) -> Bit {
    let c = &m.cloth;
    let near = c.near();
    let nrm = c.normals();
    let find = Near::new(m);
    let loops = c.loops();
    let mut edge = vec![false; c.v.len()];
    loops.iter().flatten().for_each(|&i| edge[i as usize] = true);
    let mut out = Bit::default();
    for l in &loops {
        let n = l.len();
        let pick: Vec<bool> = l.iter().map(|&i| on(&c.v[i as usize])).collect();
        if pick.iter().filter(|x| **x).count() < 4 {
            continue;
        }
        // into the cloth, on the pattern; evened out along the edge
        let mut into: Vec<Vec3> = l
            .iter()
            .map(|&i| {
                let v = c.v[i as usize].b;
                near[i as usize].iter().filter(|&&j| !edge[j as usize]).map(|&j| (c.v[j as usize].b - v).normalize_or_zero()).sum::<Vec3>().normalize_or_zero()
            })
            .collect();
        for _ in 0..14 {
            let o = into.clone();
            for k in 0..n {
                into[k] = (o[(k + n - 1) % n] + o[k] * 2.0 + o[(k + 1) % n]).normalize_or_zero();
            }
        }
        // (in under the edge, up over it, across, and down onto the cloth)
        let mut rows = vec![(-0.03f32, -0.001f32, 0.6f32), (-0.03, 1.0, 1.0)];
        rows.extend((1..=steps).map(|j| (j as f32 / steps as f32, 1.0 + 0.12 * ((j as f32 / steps as f32) * 3.1416).sin(), 1.0)));
        // (a lapel close up: its edge is crisp, and it shades the front it lies on. Without them it was one moulded shape with the
        // coat. A groove where the stitches draw it in was as deep as the edge itself: two lapels, one on the other)
        if high > 0.005 && steps > 4 {
            rows.pop();
            rows.extend([(0.90, 1.0, 0.93), (0.985, 0.96, 1.0), (1.0, 0.70, 0.85), (1.005, 0.06, 0.42), (1.10, 0.03, 0.62)]);
        }
        rows.push((if high > 0.005 && steps > 4 { 1.16 } else { 1.02 }, -0.001, 0.6));
        let count = rows.len();
        let mut last: Option<Vec<u32>> = None;
        let mut run = 0.0;
        // Places along the edge: the cloth's own corners, and more between two where the width changes at once (the notch of
        // a lapel is smaller than the cloth's triangles, and was a dent)
        let mut places: Vec<(Vec3, Vec3, bool, f32)> = vec![];
        for k in 0..=n {
            let i = k % n;
            let v = &c.v[l[i] as usize];
            places.push((v.b, into[i], pick[i], wide(v)));
            let j = (i + 1) % n;
            if k < n && steps > 4 && high > 0.005 && pick[i] && pick[j] {
                let (to, side) = (c.v[l[j] as usize].b, into[j]);
                let more: Vec<_> = (1..8)
                    .map(|s| {
                        let t = s as f32 / 8.0;
                        let mut at = *v;
                        at.b = v.b.lerp(to, t);
                        (at.b, into[i].lerp(side, t).normalize_or_zero(), true, wide(&at))
                    })
                    .collect();
                let (lo, hi) = more.iter().fold((f32::MAX, 0.0f32), |(a, b), m| (a.min(m.3), b.max(m.3)));
                if hi - lo > 0.05 {
                    places.extend(more);
                }
            }
        }
        for k in 0..places.len() {
            let (b, into, picked, wide) = places[k];
            if !picked {
                last = None;
                continue;
            }
            if k > 0 {
                run += (places[k - 1].0 - b).length();
            }
            let mut ids = vec![0u32; count];
            let mut ok = true;
            for (r, (f, h, shade)) in rows.iter().enumerate() {
                let q = b + into * (wide * f.max(0.0));
                match find.at(m, &nrm, q) {
                    Some(s) => {
                        let lift = if *h < 0.0 { *h } else { high * h };
                        ids[r] = out.push(s.p + s.n * lift - (into * (f.min(0.0) * -0.02)), [run, wide * f], &s, *shade);
                    }
                    None => ok = false,
                }
            }
            if !ok {
                last = None;
                continue;
            }
            if let Some(p) = &last {
                for r in 0..count - 1 {
                    // (the edge runs with the cloth on its left)
                    out.tris.extend([[p[r], ids[r], p[r + 1]], [ids[r], ids[r + 1], p[r + 1]]]);
                }
            }
            last = Some(ids);
        }
    }
    out
}
