//! Hanging cloth on a body: a short cloth simulation at generation time. The person stands at ease (arms down, the
//! way people are mostly seen), the cut cloth is a little longer and wider than the body it was cut from, and
//! gravity, the body and what is worn under it do the rest: folds at the elbows and armpits, cloth stacking over
//! the shoes, a shirt hanging from the shoulders and the belly. The draped shape is then taken back to the pose
//! the model is stored in, so every clip starts from it.

use super::body::Body;
use super::cut::{arm, Cloth};
use super::pack::pack;
use super::rig::{sstep, W};
use glam::{Mat3, Quat, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// A blend of bone movements: where a point of the stored pose goes when the person stands at ease.
#[derive(Clone, Copy)]
pub struct Move {
    pub m: Mat3,
    pub t: Vec3,
}

/// How each bone moves from the stored pose to standing at ease (or another stance: `aim` turns a bone so that its
/// line to the next one points along a direction).
pub fn stance(b: &Body, aim: &[(&str, &str, Vec3)]) -> Vec<(Quat, Vec3)> {
    let n = b.bones.len();
    let mut rot = vec![Quat::IDENTITY; n];
    let mut pos: Vec<Vec3> = b.bones.iter().map(|x| x.pos).collect();
    for i in 0..n {
        if let Some(p) = b.bones[i].parent {
            rot[i] = rot[p];
            pos[i] = pos[p] + rot[p] * (b.bones[i].pos - b.bones[p].pos);
        }
        if let Some((_, to, d)) = aim.iter().find(|a| a.0 == b.bones[i].name) {
            let now = rot[i] * (b.at(to) - b.bones[i].pos).normalize();
            rot[i] = Quat::from_rotation_arc(now, d.normalize()) * rot[i];
        }
    }
    (0..n).map(|i| (rot[i], pos[i] - rot[i] * b.bones[i].pos)).collect()
}

/// At ease: arms hanging a little off the body, elbows and knees not quite straight.
pub fn at_ease(b: &Body) -> Vec<(Quat, Vec3)> {
    let mut aim = vec![];
    for (s, x) in [("l", 1.0f32), ("r", -1.0)] {
        let a = |n: &str| -> &'static str {
            match (n, s) {
                ("upperarm", "l") => "upperarm_l",
                ("upperarm", _) => "upperarm_r",
                ("lowerarm", "l") => "lowerarm_l",
                ("lowerarm", _) => "lowerarm_r",
                ("hand", "l") => "hand_l",
                ("hand", _) => "hand_r",
                ("thigh", "l") => "thigh_l",
                ("thigh", _) => "thigh_r",
                ("calf", "l") => "calf_l",
                ("calf", _) => "calf_r",
                ("foot", "l") => "foot_l",
                _ => "foot_r",
            }
        };
        aim.push((a("upperarm"), a("lowerarm"), Vec3::new(0.24 * x, -1.0, -0.06)));
        aim.push((a("lowerarm"), a("hand"), Vec3::new(0.10 * x, -1.0, 0.32)));
        aim.push((a("thigh"), a("calf"), Vec3::new(0.055 * x, -1.0, 0.035)));
        aim.push((a("calf"), a("foot"), Vec3::new(0.055 * x, -1.0, -0.075)));
    }
    stance(b, &aim)
}

pub fn blend(w: &W, bones: &[(Quat, Vec3)]) -> Move {
    let mut m = Move { m: Mat3::ZERO, t: Vec3::ZERO };
    for i in 0..w.n as usize {
        let (q, t) = bones[w.b[i] as usize];
        m.m += Mat3::from_quat(q) * w.w[i];
        m.t += t * w.w[i];
    }
    m
}

/// The parts of the body cloth can meet: a sleeve meets its arm and the trunk, a trouser leg its own leg.
pub const TRUNK: u8 = 1;
const ARM_L: u8 = 2;
const ARM_R: u8 = 4;
pub const LEG_L: u8 = 8;
pub const LEG_R: u8 = 16;

fn part_of(b: Vec3) -> u8 {
    if arm(b) > -0.1 {
        if b.x > 0.0 { ARM_L } else { ARM_R }
    } else if b.y < -0.2 {
        if b.x > 0.0 { LEG_L } else { LEG_R }
    } else {
        TRUNK
    }
}

/// What a finished garment's cloth over base vertex `b` can press on. (Not a trunk's cloth on the arms: hanging, they
/// press into it, as arms do.)
pub fn presses_on(b: Vec3) -> u8 {
    match part_of(b) {
        TRUNK => TRUNK | LEG_L | LEG_R,
        own => own | TRUNK,
    }
}

/// The body as something cloth lies on: the skin standing at ease, thickened by what is worn already.
pub struct Form {
    pub bones: Vec<(Quat, Vec3)>,
    pub v: Vec<Vec3>,
    pub n: Vec<Vec3>,
    pub out: Vec<f32>,
    /// triangles, what part they are of, and a ball round each
    tris: Vec<([u32; 3], u8, Vec3, f32)>,
    /// triangles by cell of a grid from `low`, `size` cells each way
    grid: Vec<Vec<u32>>,
    low: glam::IVec3,
    size: glam::IVec3,
}

const CELL: f32 = 0.035;

/// Where cloth touches: the skin's vertices and weights, the normal there, how far out it is.
#[derive(Clone, Copy)]
pub struct Touch {
    pub r: [u32; 3],
    pub w: [f32; 3],
    pub n: Vec3,
    pub d: f32,
    /// how far beside it along the skin (beyond the edge of the form: past a wrist)
    pub off: f32,
}

impl Form {
    pub fn new(skin: &[Vec3], w: &[W], out: &[f32], bones: Vec<(Quat, Vec3)>) -> Form {
        let p = pack();
        let v: Vec<Vec3> = skin
            .iter()
            .zip(w)
            .map(|(q, w)| {
                let m = blend(w, &bones);
                m.m * *q + m.t
            })
            .collect();
        let n = super::mesh_normals(&v, &p.skin_tri);
        let (lo, hi) = p.skin_tri.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |a, &i| (a.0.min(v[i as usize]), a.1.max(v[i as usize])));
        let low = (lo / CELL).floor().as_ivec3();
        let size = (hi / CELL).floor().as_ivec3() - low + 1;
        let grid = vec![vec![]; (size.x * size.y * size.z) as usize];
        let mut f = Form { bones, v, n, out: out.to_vec(), tris: vec![], grid, low, size };
        for t in &p.skin_tri {
            let c = (p.base[t[0] as usize] + p.base[t[1] as usize] + p.base[t[2] as usize]) / 3.0;
            // (the head's fine triangles, the hands: no cloth lies there)
            if c.y > 6.9 || arm(c) > 0.0 && super::cut::arm_at(c).0 > super::cut::T_WRIST + 0.45 {
                continue;
            }
            let q = t.map(|i| f.v[i as usize]);
            let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
            let id = f.tris.len() as u32;
            let mid = (q[0] + q[1] + q[2]) / 3.0;
            f.tris.push((*t, part_of(c), mid, q.iter().map(|x| x.distance(mid)).fold(0.0, f32::max)));
            let (a, z) = ((lo / CELL).floor().as_ivec3(), (hi / CELL).floor().as_ivec3());
            for x in a.x..=z.x {
                for y in a.y..=z.y {
                    for zz in a.z..=z.z {
                        let k = f.cell(x, y, zz).unwrap_or(0);
                        f.grid[k].push(id);
                    }
                }
            }
        }
        f
    }

    fn cell(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let q = glam::IVec3::new(x, y, z) - self.low;
        (q.cmpge(glam::IVec3::ZERO).all() && q.cmplt(self.size).all()).then(|| ((q.x * self.size.y + q.y) * self.size.z + q.z) as usize)
    }

    /// The nearest place on the body, within about `reach` cells.
    pub fn touch(&self, p: Vec3, parts: u8, reach: i32) -> Option<Touch> {
        let c = (p / CELL).floor().as_ivec3();
        let mut best: Option<(f32, u32, Vec3)> = None;
        let mut near = f32::MAX;
        for r in 0..=reach {
            // (shell by shell; one shell further than the first hit, whose cells can hold a nearer one)
            if best.is_some_and(|b| b.0 < ((r - 1) as f32 * CELL).max(0.0).powi(2)) {
                break;
            }
            for x in -r..=r {
                for y in -r..=r {
                    let edge = x.abs() == r || y.abs() == r;
                    let mut z = -r;
                    while z <= r {
                        if let Some(l) = self.cell(c.x + x, c.y + y, c.z + z) {
                            for &i in &self.grid[l] {
                                let (t, k, mid, ball) = self.tris[i as usize];
                                if k & parts == 0 || (p - mid).length_squared() > (near + ball) * (near + ball) {
                                    continue;
                                }
                                let (q, w) = closest(p, t.map(|i| self.v[i as usize]));
                                let d = (q - p).length_squared();
                                if best.is_none_or(|b| d < b.0) {
                                    best = Some((d, i, w));
                                    near = d.sqrt();
                                }
                            }
                        }
                        z += if edge || r == 0 { 1 } else { 2 * r };
                    }
                }
            }
        }
        best.map(|(_, i, w)| {
            let t = self.tris[i as usize].0;
            let at = |v: &[Vec3]| v[t[0] as usize] * w.x + v[t[1] as usize] * w.y + v[t[2] as usize] * w.z;
            let n = at(&self.n).normalize_or(Vec3::Y);
            let d = (p - at(&self.v)).dot(n);
            Touch { r: t, w: w.to_array(), n, d, off: (p - at(&self.v) - n * d).length() }
        })
    }
    /// Lifts what lies in skin that is still drawn out of it: coarse cloth, collars and straps cut corners. `room`: how far
    /// each vertex of fine cloth may come up beside that (`press_under`), empty for coarse cloth.
    pub fn clear(&self, p: &mut super::Piece, covered: &[bool], room: &[f32]) {
        let base = &pack().base;
        let was = p.pos.clone();
        let mut drawn = vec![false; covered.len()];
        for t in pack().skin_tri.iter().filter(|t| t.iter().any(|&i| !covered[i as usize])) {
            t.iter().for_each(|&i| drawn[i as usize] = true);
        }
        // (and the skin taken out right beside it: cloth deep in that would show the edge of what is drawn)
        let mut beside = drawn.clone();
        for t in pack().skin_tri.iter().filter(|t| t.iter().any(|&i| drawn[i as usize])) {
            t.iter().for_each(|&i| beside[i as usize] = true);
        }
        // (first the skin's own corners, a collar bone say, that come through between the cloth's)
        let m: Vec<Move> = p.weights.iter().map(|w| blend(w, &self.bones)).collect();
        let mut q: Vec<Vec3> = p.pos.iter().zip(&m).map(|(q, m)| m.m * *q + m.t).collect();
        let on: Vec<u8> = p.refs.iter().map(|r| part_of(base[r[0] as usize])).collect();
        let edge: Vec<usize> = (0..drawn.len()).filter(|&i| drawn[i] && covered[i] || drawn[i] && base[i].y > 3.5 && base[i].y < 6.0).collect();
        for t in &p.tris {
            let [a, b, c] = t.map(|i| i as usize);
            let (lo, hi) = (q[a].min(q[b]).min(q[c]) - 0.004, q[a].max(q[b]).max(q[c]) + 0.004);
            let n = (q[b] - q[a]).cross(q[c] - q[a]).normalize_or_zero();
            for &i in &edge {
                let v = self.v[i];
                if v.cmplt(lo).any() || v.cmpgt(hi).any() || self.n[i].dot(n) < 0.4 || part_of(base[i]) != on[a] {
                    continue;
                }
                let (at, w) = closest(v, [q[a], q[b], q[c]]);
                let d = (v - at).dot(n);
                if w.min_element() > 0.02 && d > -0.0010 && d < 0.009 {
                    [a, b, c].iter().for_each(|&k| q[k] += n * (d + 0.0016));
                }
            }
        }
        p.pos.iter_mut().zip(&m).zip(&q).for_each(|((p, m), q)| *p = m.m.inverse() * (*q - m.t));
        // (what faces the skin is the inside of a turned hem: it stays under its own cloth)
        let mut face = vec![Vec3::ZERO; q.len()];
        for t in &p.tris {
            let [a, b, c] = t.map(|i| q[i as usize]);
            t.iter().for_each(|&i| face[i as usize] += (b - a).cross(c - a));
        }
        for i in 0..p.pos.len() {
            let m = m[i];
            let on = presses_on(base[p.refs[i][0] as usize]);
            // (lifted off one fold of the skin it can still be in the next)
            for _ in 0..3 {
                let Some(t) = self.touch(m.m * p.pos[i] + m.t, on, 1) else { break };
                // (where the skin is taken out, a garment may lie in it by a little: into the armpit)
                let least = if (0..3).any(|j| t.w[j] > 0.0 && drawn[t.r[j] as usize]) { if face[i].dot(t.n) < 0.0 { 0.0010 } else { 0.0030 } } else if (0..3).any(|j| t.w[j] > 0.0 && beside[t.r[j] as usize]) { -0.0010 } else { -0.018 };
                if t.d >= least || t.d < -0.05 || t.off > 0.02 {
                    break;
                }
                p.pos[i] += m.m.inverse() * (t.n * (least + 0.0002 - t.d));
            }
        }
        // (the two sides of a seam are vertices of their own in one place: they stay in one place)
        let key = |v: Vec3| v.to_array().map(|x| (x * 20000.0).round() as i32);
        let sewn = |pos: &mut [Vec3]| {
            let mut far: HashMap<[i32; 3], Vec3> = HashMap::new();
            for (a, b) in was.iter().zip(pos.iter()) {
                let d = far.entry(key(*a)).or_insert(Vec3::ZERO);
                if (*b - *a).length_squared() > d.length_squared() {
                    *d = *b - *a;
                }
            }
            pos.iter_mut().zip(&was).for_each(|(b, a)| *b = *a + far[&key(*a)]);
        };
        sewn(&mut p.pos);
        if room.len() != p.pos.len() {
            return;
        }
        // the cloth beside what was lifted comes up with it, less and less: skin that is drawn ends along a line of its
        // triangles, and where cloth had been pressed in under a cardigan that line stood across the chest as teeth
        let mut up: Vec<Vec3> = p.pos.iter().zip(&was).map(|(a, b)| *a - *b).collect();
        // (the strip turned in at a hem may come up a long way under its cloth, and takes nothing along: its neighbours stood
        // through a sleeve as torn corners)
        let strip: Vec<bool> = up.iter().zip(&m).zip(&face).map(|((u, m), f)| (m.m * *u).dot(*f) < 0.0).collect();
        for _ in 0..24 {
            let mut more = false;
            for t in &p.tris {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    let fall = (was[a] - was[b]).length() * 0.3;
                    for (a, b) in [(a, b), (b, a)].into_iter().filter(|(_, b)| !strip[*b]) {
                        let want = (up[b].length() - fall).min(room[a]);
                        if want > up[a].length() + 1e-5 {
                            up[a] = up[b].normalize_or_zero() * want;
                            more = true;
                        }
                    }
                }
            }
            if !more {
                break;
            }
        }
        let mut pos: Vec<Vec3> = was.iter().zip(&up).map(|(w, u)| *w + *u).collect();
        sewn(&mut pos);
        // (round a bend, under the arm, that can lead into the skin: what would come nearer to it than it may stays)
        let depth = |q: Vec3, i: usize| self.touch(m[i].m * q + m[i].t, presses_on(base[p.refs[i][0] as usize]), 2).map_or((1.0, false), |t| (t.d, (0..3).any(|j| t.w[j] > 0.0 && drawn[t.r[j] as usize])));
        let stay: std::collections::HashSet<[i32; 3]> = (0..pos.len())
            .filter(|&i| pos[i] != p.pos[i])
            .filter(|&i| {
                // (nor may it come from over skin that is taken out to lie in skin that is drawn)
                let ((d, open), (had, was_open)) = (depth(pos[i], i), depth(p.pos[i], i));
                d < 0.0032 && (d < had - 1e-5 || open && !was_open)
            })
            .map(|i| key(was[i]))
            .collect();
        for i in (0..pos.len()).filter(|&i| !stay.contains(&key(was[i]))) {
            p.pos[i] = pos[i];
        }
    }

    fn under(&self, t: &Touch) -> f32 {
        (0..3).map(|j| self.out[t.r[j] as usize] * t.w[j]).sum()
    }
}

/// Take out the triangles of a crowd figure's inner layer that lie wholly under what is worn over it, on the upper chest, round the neck
/// and on the shoulders (below, hems and openings swing and show what is under them): there is nothing of them to see but where they come through.
pub fn drop_under(p: &mut super::Piece, above: &[[Vec3; 3]], skin: &[Vec3]) {
    let base = &pack().base;
    let high: Vec<bool> = p.refs.iter().map(|r| base[r[0] as usize].y > 3.4).collect();
    let near: Vec<([Vec3; 3], Vec3, Vec3)> = above.iter().map(|t| (*t, t[0].min(t[1]).min(t[2]) - 0.05, t[0].max(t[1]).max(t[2]) + 0.05)).collect();
    let out: Vec<Vec3> = p.refs.iter().zip(&p.ref_w).map(|(r, w)| (0..3).map(|j| skin[r[j] as usize] * w[j]).sum::<Vec3>().normalize_or(Vec3::Y)).collect();
    let covered = |q: Vec3, n: Vec3| {
        near.iter().any(|(t, lo, hi)| {
            let m = (t[1] - t[0]).cross(t[2] - t[0]);
            if q.cmplt(*lo).any() || q.cmpgt(*hi).any() || m.dot(n) <= 0.3 * m.length() {
                return false;
            }
            // (straight out from it, up to 4 cm above it or 1.5 below: there the cloth above is)
            let d = (t[0] - q).dot(m) / m.dot(n);
            let at = q + n * d;
            (-0.015..0.04).contains(&d) && (0..3).all(|k| (t[(k + 1) % 3] - t[k]).cross(at - t[k]).dot(m) >= 0.0)
        })
    };
    let under: Vec<bool> = (0..p.pos.len()).map(|i| high[i] && covered(p.pos[i], out[i])).collect();
    let (pos, tris) = (&p.pos, &mut p.tris);
    tris.retain(|t| {
        let t = t.map(|i| i as usize);
        // (all over it, not at its corners alone: a large one reaches across an opening)
        let across = [[4.0, 1.0, 1.0], [1.0, 4.0, 1.0], [1.0, 1.0, 4.0], [3.0, 3.0, 0.0], [0.0, 3.0, 3.0], [3.0, 0.0, 3.0], [2.0, 2.0, 2.0]];
        !(t.iter().all(|&i| under[i])
            && across.iter().all(|w| {
                let at = |v: &[Vec3]| (0..3).map(|j| v[t[j]] * (w[j] / 6.0)).sum::<Vec3>();
                covered(at(pos), at(&out).normalize_or(Vec3::Y))
            }))
    });
    p.compact();
}

/// Press a garment in under what is worn over it (`above`: its triangles). The few large triangles of a figure in a
/// crowd cut through each other where finer cloth lies in layers; `fine` cloth is pressed at its corners alone.
/// Returns how far each vertex could come up again without coming through (`Form::clear`), for fine cloth.
pub fn press_under(p: &mut super::Piece, above: &[[Vec3; 3]], skin: &[Vec3], fine: bool) -> Vec<f32> {
    let base = &pack().base;
    let mut out: Vec<Vec3> = p.refs.iter().zip(&p.ref_w).map(|(r, w)| (0..3).map(|j| skin[r[j] as usize] * w[j]).sum::<Vec3>().normalize_or(Vec3::Y)).collect();
    // (collars stand up beside each other: they are not pressed. Behind, the necklines are higher)
    let flat = ["dress", "gown", "tunic", "vest", "chemise"].contains(&p.name.as_str());
    let neck: Vec<bool> = p.refs.iter().map(|r| base[r[0] as usize]).map(|b| !flat && b.y > if b.z < 0.1 { 5.45 } else { 5.1 } && b.x.abs() < 0.8).collect();
    let above: Vec<([Vec3; 3], Vec3, Vec3, Vec3)> = above
        .iter()
        .map(|&t| (t, (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero(), t[0].min(t[1]).min(t[2]) - 0.03, t[0].max(t[1]).max(t[2]) + 0.03))
        .collect();
    // (which of them are near a place: fine cloth has thousands)
    let cell = |q: Vec3| (q / 0.05).floor().as_ivec3();
    let mut cells: std::collections::HashMap<glam::IVec3, Vec<u32>> = std::collections::HashMap::new();
    for (k, (_, _, lo, hi)) in above.iter().enumerate() {
        let (a, b) = (cell(*lo), cell(*hi));
        for x in a.x..=b.x {
            for y in a.y..=b.y {
                for z in a.z..=b.z {
                    cells.entry(glam::IVec3::new(x, y, z)).or_default().push(k as u32);
                }
            }
        }
    }
    let was = p.pos.clone();
    // (cloth has two vertices in one place where the pattern's pieces meet: they go in together, or the seam gapes)
    let twins: Vec<Vec<usize>> = {
        let mut at: std::collections::BTreeMap<[u32; 3], Vec<usize>> = Default::default();
        was.iter().enumerate().for_each(|(i, q)| at.entry(q.to_array().map(f32::to_bits)).or_default().push(i));
        at.into_values().filter(|g| fine && g.len() > 1).collect()
    };
    for g in &twins {
        let n = g.iter().map(|&i| out[i]).sum::<Vec3>().normalize_or(Vec3::Y);
        g.iter().for_each(|&i| out[i] = n);
    }
    // (what was not pressed has nothing to come back from)
    let mut room: Vec<f32> = neck.iter().map(|&n| if n { 0.0 } else { 1.0 }).collect();
    // (a band sewn on goes in less deep than the cloth under it: as deep, it came and went in tatters along a sash)
    let deep = if p.sim == "cloth:edging" { 0.0045 } else { 0.009 };
    // (never further than cloth lies off cloth)
    let near = |q: Vec3, i: usize| was[i] + (q - was[i]).clamp_length_max(0.018);
    for _ in 0..2 {
        // its corners under the triangles above, and a little under their edges
        for i in (0..p.pos.len()).filter(|&i| !neck[i]) {
            let mut q = p.pos[i];
            for (t, n, lo, hi) in cells.get(&cell(q)).into_iter().flatten().map(|&k| &above[k as usize]) {
                if n.dot(out[i]) < 0.3 || q.cmplt(*lo).any() || q.cmpgt(*hi).any() {
                    continue;
                }
                let (at, w) = closest(q, *t);
                let d = (q - at).dot(*n);
                let beside = (q - at - *n * d).length();
                if beside < 0.022 && d < 0.03 {
                    // (pressed 9 mm under, it is still under after 6)
                    room[i] = room[i].min(deep - 0.003 + beside * 0.35);
                }
                let want = if w.min_element() > 0.001 { -deep } else { -deep + beside * 0.35 };
                if beside < 0.022 && d > want && d < 0.03 {
                    q += out[i] * (want - d);
                }
            }
            p.pos[i] = near(q, i);
        }
        // its triangles under the corners above
        for t in p.tris.iter().filter(|_| !fine) {
            let [a, b, c] = t.map(|i| i as usize);
            if neck[a] || neck[b] || neck[c] {
                continue;
            }
            let q = [p.pos[a], p.pos[b], p.pos[c]];
            let (lo, hi) = (q[0].min(q[1]).min(q[2]) - 0.02, q[0].max(q[1]).max(q[2]) + 0.02);
            let n = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero();
            let mut most = 0.0f32;
            for (t, m, _, _) in above.iter().filter(|x| x.1.dot(n) > 0.3) {
                for v in t.iter().filter(|v| v.cmpge(lo).all() && v.cmple(hi).all()) {
                    let (at, w) = closest(*v, q);
                    let d = (at - *v).dot(*m);
                    if w.min_element() > 0.02 && d > -0.003 && d < 0.02 {
                        most = most.max(d + 0.003);
                    }
                }
            }
            [a, b, c].iter().for_each(|&k| p.pos[k] = near(p.pos[k] - out[k] * most, k));
        }
    }
    if fine {
        // the cloth beside what was pressed goes in with it, less and less over some centimetres: a step there would
        // stand along the edge of an open jacket as a row of teeth
        let mut deep: Vec<f32> = p.pos.iter().zip(&was).map(|(a, b)| (*a - *b).length()).collect();
        for _ in 0..24 {
            let mut next = deep.clone();
            for t in &p.tris {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    let fall = (was[a] - was[b]).length() * 0.16;
                    next[a] = next[a].max(deep[b] - fall);
                    next[b] = next[b].max(deep[a] - fall);
                }
            }
            for g in &twins {
                let most = g.iter().map(|&i| next[i]).fold(0.0, f32::max);
                g.iter().for_each(|&i| next[i] = most);
            }
            if next == deep {
                break;
            }
            deep = next;
        }
        // (up into the neck too: stopped at its line, the cloth had a step across the chest below the collar)
        for i in 0..p.pos.len() {
            let more = deep[i] - (p.pos[i] - was[i]).length();
            if more > 1e-5 {
                p.pos[i] -= out[i] * more;
            }
        }
        // (and beside what is covered it comes up less)
        for _ in 0..24 {
            let mut less = false;
            for t in &p.tris {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    let rise = (was[a] - was[b]).length() * 0.5;
                    for (a, b) in [(a, b), (b, a)] {
                        if room[a] > room[b] + rise + 1e-5 {
                            room[a] = room[b] + rise;
                            less = true;
                        }
                    }
                }
            }
            if !less {
                break;
            }
        }
        return room;
    }
    vec![]
}

/// The closest point of a triangle, and its weights there.
pub fn closest(p: Vec3, [a, b, c]: [Vec3; 3]) -> (Vec3, Vec3) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Vec3::X);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Vec3::Y);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-12);
        return (a + ab * v, Vec3::new(1.0 - v, v, 0.0));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Vec3::Z);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-12);
        return (a + ac * w, Vec3::new(1.0 - w, 0.0, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-12);
        return (b + (c - b) * w, Vec3::new(0.0, 1.0 - w, w));
    }
    let den = 1.0 / (va + vb + vc).max(1e-20);
    let (v, w) = (vb * den, vc * den);
    (a + ab * v + ac * w, Vec3::new(1.0 - v - w, v, w))
}

/// How a cloth hangs.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    /// how it resists bending: 0 silk .. 1 thick leather
    pub stiff: f32,
    /// rounds of the solver
    pub rounds: usize,
    /// how far off what is under it the cloth lies at the least (metres)
    pub gap: f32,
    /// how it grips what it lies on, 0..1
    pub grip: f32,
    /// it lies over the arms too (a cloak)
    pub wraps: bool,
    /// it has no sleeves: the arm that hangs beside it does not push its edge out
    pub bare: bool,
}

/// Hang `c` on the form. `ws`: each vertex's bones; `hold`: how fast each vertex is held to its place on the body
/// (a waistband, a neckline: 1; free cloth: 0); `size(a, b)`: how much longer the pattern is along an edge than the
/// cloth as it was cut. Vertices come back in the stored pose.
pub fn hang(c: &mut Cloth, form: &Form, ws: &[W], hold: &[f32], size: impl Fn(&Cloth, u32, u32) -> f32, h: &Hand, seed: u64) -> Vec<Option<Touch>> {
    let n = c.v.len();
    let mv: Vec<Move> = ws.iter().map(|w| blend(w, &form.bones)).collect();
    // --- the pattern: edges with their lengths, and the pairs across each edge, which resist bending
    let mut edge: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    let mut list: Vec<(u32, u32)> = vec![];
    for t in &c.tris {
        for k in 0..3 {
            let (a, b, o) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let key = (a.min(b), a.max(b));
            match edge.get_mut(&key) {
                Some(e) => e.1 = o,
                None => {
                    edge.insert(key, (o, u32::MAX));
                    list.push(key);
                }
            }
        }
    }
    let len = |a: u32, b: u32| (c.v[a as usize].p - c.v[b as usize].p).length();
    let mut links: Vec<(u32, u32, f32, f32, f32)> = vec![];
    for &(a, b) in &list {
        // (a, b, length, stiffness when stretched, when squeezed)
        links.push((a, b, len(a, b) * size(c, a, b), 0.95, 0.35 + 0.4 * h.stiff));
        let (x, y) = edge[&(a, b)];
        if y != u32::MAX {
            let k = 0.02 + 0.35 * h.stiff * h.stiff;
            links.push((x, y, len(x, y) * size(c, x, y).max(1.0), k * 0.5, k));
        }
    }
    // --- start from the cut cloth, moved with the body
    let mut rng = super::profile::Rng::new(seed ^ 0xd7a9e);
    let mut x: Vec<Vec3> = (0..n).map(|i| mv[i].m * c.v[i].p + mv[i].t).collect();
    let home = x.clone();
    // (a hair's breadth of unevenness decides which way each fold falls)
    let noise: Vec<Vec3> = (0..n).map(|_| Vec3::new(rng.f() - 0.5, rng.f() - 0.5, rng.f() - 0.5) * 0.002).collect();
    x.iter_mut().zip(&noise).zip(hold).for_each(|((p, d), h)| *p += *d * (1.0 - h));
    let parts: Vec<u8> = c
        .v
        .iter()
        .map(|v| {
            let own = part_of(v.b);
            if h.wraps {
                TRUNK | LEG_L | LEG_R | ARM_L | ARM_R
            } else if v.hang > 0.0 {
                TRUNK | LEG_L | LEG_R
            } else if own == TRUNK {
                TRUNK | if v.b.x > 0.0 { LEG_L } else { LEG_R } | if arm(v.b) > -0.5 && !h.bare { if v.b.x > 0.0 { ARM_L } else { ARM_R } } else { 0 }
            } else {
                own | TRUNK
            }
        })
        .collect();
    let split: Vec<f32> = c.v.iter().map(|v| if v.b.y < -0.45 && v.hang == 0.0 && arm(v.b) < 0.0 { v.b.x.signum() } else { 0.0 }).collect();
    // (from the top down, so that a pull runs the whole length of the cloth in one round)
    links.sort_by(|a, b| (x[b.0 as usize].y + x[b.1 as usize].y).total_cmp(&(x[a.0 as usize].y + x[a.1 as usize].y)));
    let top = home.iter().map(|q| q.y).fold(f32::MIN, f32::max);
    let low: Vec<f32> = home.iter().map(|q| 0.012 + 0.05 * (top - q.y)).collect();
    let mut old = x.clone();
    let mut touch: Vec<Option<Touch>> = vec![None; n];
    let dt2 = 9.81 * (1.0 / 60.0f32).powi(2) * 0.12;
    for round in 0..h.rounds {
        let fast = 0.92;
        for i in 0..n {
            let v = (x[i] - old[i]) * fast;
            old[i] = x[i];
            x[i] += v.clamp_length_max(0.02) - Vec3::Y * dt2;
        }
        let solve = |x: &mut [Vec3], &(a, b, l, s, q): &(u32, u32, f32, f32, f32)| {
            let (a, b) = (a as usize, b as usize);
            let d = x[b] - x[a];
            let now = d.length().max(1e-7);
            let k = if now > l { s } else { q };
            let (wa, wb) = (1.0 - hold[a] * 0.9, 1.0 - hold[b] * 0.9);
            let m = d * (k * (now - l) / (now * (wa + wb).max(1e-3)));
            x[a] += m * wa;
            x[b] -= m * wb;
        };
        links.iter().for_each(|l| solve(&mut x, l));
        // (what a few rounds cannot carry down the whole length of the cloth: it is no longer than it is)
        for i in 0..n {
            x[i].y = x[i].y.max(home[i].y - low[i]);
        }
        if round % 8 == 0 {
            touch.par_iter_mut().enumerate().with_min_len(1024).for_each(|(i, t)| *t = form.touch(x[i], parts[i], 1));
        }
        for i in 0..n {
            if hold[i] > 0.0 {
                x[i] = x[i].lerp(home[i], hold[i] * hold[i] * 0.8);
            }
            if let Some(t) = &touch[i] {
                let at = form.v[t.r[0] as usize] * t.w[0] + form.v[t.r[1] as usize] * t.w[1] + form.v[t.r[2] as usize] * t.w[2];
                let want = form.under(t) + h.gap;
                let d = (x[i] - at).dot(t.n);
                if d < want && d > -0.08 && t.off < 0.02 {
                    x[i] += t.n * (want - d);
                    let v = x[i] - old[i];
                    let slide = v - t.n * v.dot(t.n);
                    old[i] += slide * h.grip;
                }
            }
            if split[i] != 0.0 && x[i].x * split[i] < 0.0015 {
                x[i].x = split[i] * 0.0015;
            }
        }
    }
    // --- ease out the solver's own jitter (single vertices), then make sure of the gap
    let near = c.near();
    // (one step in, one nearly as far out: ripples as fine as the mesh go, folds stay)
    for round in 0..6 {
        let y = x.clone();
        for i in 0..n {
            if !near[i].is_empty() {
                let m = near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32;
                // (cloth crammed into the armpit settles)
                let pit = if c.v[i].hang == 0.0 && c.v[i].b.y > 2.6 && c.v[i].b.y < 5.0 { (1.0 - (arm(c.v[i].b) / 0.7).powi(2)).max(0.0) } else { 0.0 };
                let k = if round % 2 == 0 { 0.5 } else { -0.42 * (1.0 - pit) };
                x[i] = y[i] + (m - y[i]) * (k * (1.0 - hold[i]));
            }
        }
    }
    // Cloth crowded into the crook of an arm may have turned over on itself, and then shows its back: it is drawn
    // straight there until every bit of it faces outwards again.
    let face = |x: &[Vec3], t: &[u32; 3]| (x[t[1] as usize] - x[t[0] as usize]).cross(x[t[2] as usize] - x[t[0] as usize]);
    for _ in 0..40 {
        let mut over = vec![false; n];
        for t in c.tris.iter().filter(|t| t.iter().all(|&i| c.v[i as usize].hang == 0.0)) {
            let (a, b) = (face(&x, t), face(&home, t));
            if a.dot(b) < 0.1 * a.length() * b.length() {
                t.iter().for_each(|&i| over[i as usize] = true);
            }
        }
        if !over.contains(&true) {
            break;
        }
        let y = x.clone();
        for i in 0..n {
            if !near[i].is_empty() && (over[i] || near[i].iter().any(|&j| over[j as usize])) {
                let k = near[i].len() as f32;
                let went = near[i].iter().map(|&j| y[j as usize] - home[j as usize]).sum::<Vec3>() / k;
                x[i] = y[i].lerp(home[i] + went, 0.6);
            }
        }
    }
    // Folds rise off the cloth; along it the threads run on evenly. What the solver pushed vertices about within the
    // sheet would bend the seams and scallop the hems, so that part of each move is shared out over the neighbours.
    let mut up = vec![Vec3::ZERO; n];
    for t in &c.tris {
        let [a, b, d] = t.map(|i| i as usize);
        let q = (x[b] - x[a]).cross(x[d] - x[a]);
        [a, b, d].iter().for_each(|&i| up[i] += q);
    }
    up.iter_mut().for_each(|u| *u = u.normalize_or(Vec3::ZERO));
    let went: Vec<Vec3> = (0..n).map(|i| x[i] - home[i]).collect();
    let mut even = went.clone();
    for _ in 0..12 {
        let y = even.clone();
        for i in 0..n {
            if !near[i].is_empty() {
                even[i] = y[i].lerp(near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32, 0.7);
            }
        }
    }
    for i in 0..n {
        // (a few millimetres at most: sleeves that ride up a wrist stay there)
        let d = even[i] - went[i];
        x[i] += (d - up[i] * d.dot(up[i])).clamp_length_max(0.007);
    }
    // Over the chest cloth is held out by the shoulders: only wide folds, none of the pinches that crowd in from the arms.
    let calm: Vec<f32> = c.v.iter().zip(hold).map(|(v, h)| if v.hang > 0.0 { 0.0 } else { sstep(2.2, 2.9, v.b.y) * (1.0 - sstep(5.0, 5.4, v.b.y)) * sstep(-0.3, 0.3, v.b.z) * sstep(0.0, 0.25, -arm(v.b)) * (1.0 - h) }).collect();
    // (over a finger's breadth measured on the body, not over so many vertices: the mesh is uneven there)
    let mut area = vec![0.0f32; n];
    for t in &c.tris {
        let q = t.map(|i| c.v[i as usize].b);
        let a = (q[1] - q[0]).cross(q[2] - q[0]).length();
        t.iter().for_each(|&i| area[i as usize] += a);
    }
    let there: Vec<usize> = (0..n).filter(|&i| { let v = &c.v[i]; v.hang == 0.0 && area[i] > 0.0 && v.b.y > 1.7 && v.b.y < 5.9 && v.b.z > -0.8 && arm(v.b) < 0.1 }).collect();
    let mut sides: HashMap<(u32, u32), u8> = HashMap::new();
    c.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).for_each(|(a, b)| *sides.entry((a.min(b), a.max(b))).or_default() += 1);
    let rim: Vec<Vec3> = sides.iter().filter(|x| *x.1 == 1).map(|x| c.v[x.0.0 as usize].b).filter(|b| b.y > 1.5).collect();
    let inner: Vec<f32> = (0..n).into_par_iter().map(|i| if calm[i] > 0.0 { sstep(0.1, 0.45, rim.iter().map(|b| b.distance_squared(c.v[i].b)).fold(1.0, f32::min).sqrt()) } else { 0.0 }).collect();
    let mixes: Vec<(usize, Vec<(usize, f32)>)> = (0..n)
        .into_par_iter()
        .filter(|&i| calm[i] > 0.0 && area[i] > 0.0)
        .map(|i| {
            let b = c.v[i].b;
            // (the two fronts of an open jacket are two cloths)
            let mut m: Vec<(usize, f32)> = there.iter().map(|&j| (j, c.v[j].b.distance_squared(b))).filter(|x| x.1 < 0.25).map(|(j, d)| (j, area[j] * (-d / 0.06).exp())).filter(|&(j, _)| x[j].distance(x[i]) < 0.12).collect();
            let all: f32 = m.iter().map(|x| x.1).sum();
            m.iter_mut().for_each(|x| x.1 *= calm[i] / all);
            m.push((i, 1.0 - calm[i]));
            (i, m)
        })
        .collect();
    for _ in 0..3 {
        let y = x.clone();
        for (i, m) in &mixes {
            let d = m.iter().map(|&(j, k)| y[j] * k).sum::<Vec3>() - y[*i];
            // (near an edge in and out only: along the cloth the edges of an opening stay straight)
            x[*i] += (up[*i] * d.dot(up[*i])).lerp(d, inner[*i]);
        }
    }
    // The edges of an opening fall in one line from the chest to the hem.
    let mut beside: Vec<Vec<u32>> = vec![vec![]; n];
    for &(a, b) in sides.iter().filter(|x| *x.1 == 1).map(|x| x.0) {
        beside[a as usize].push(b);
        beside[b as usize].push(a);
    }
    let line: Vec<usize> = (0..n).filter(|&i| { let b = c.v[i].b; beside[i].len() == 2 && c.v[i].hang == 0.0 && b.z > 0.3 && b.x.abs() < 1.6 && b.y < 5.2 && arm(b) < 0.0 && beside[i].iter().all(|&j| { let d = c.v[j as usize].b - b; d.y.abs() > 0.8 * d.x.abs() }) }).collect();
    let before = x.clone();
    for _ in 0..40 {
        let y = x.clone();
        line.iter().for_each(|&i| x[i] = y[i].lerp((y[beside[i][0] as usize] + y[beside[i][1] as usize]) * 0.5, 0.5));
    }
    // (and the cloth beside them goes with them)
    let mut moved: Vec<Vec3> = (0..n).map(|i| x[i] - before[i]).collect();
    let fixed: std::collections::HashSet<usize> = line.iter().copied().collect();
    for _ in 0..if line.is_empty() { 0 } else { 6 } {
        let y = moved.clone();
        (0..n).filter(|i| !fixed.contains(i) && !near[*i].is_empty()).for_each(|i| moved[i] = near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32);
    }
    (0..n).for_each(|i| x[i] = before[i] + moved[i]);
    if h.wraps {
        // (a cloak goes round the hands, which the form leaves out)
        for side in [1.0f32, -1.0] {
            let of: Vec<Vec3> = pack().base.iter().zip(&form.v).filter(|(b, _)| b.x * side > 0.0 && arm(**b) > 0.0 && super::cut::arm_at(**b).0 > super::cut::T_WRIST + 0.3).map(|x| *x.1).collect();
            let mid = of.iter().sum::<Vec3>() / of.len().max(1) as f32;
            let wide = of.iter().map(|p| (p.x - mid.x).hypot(p.z - mid.z)).fold(0.0, f32::max) + 0.02;
            let tall = of.iter().map(|p| (p.y - mid.y).abs()).fold(0.0, f32::max) + 0.05;
            let out = Vec3::new(mid.x, 0.0, mid.z).normalize_or(Vec3::X);
            for _ in 0..12 {
                let y = x.clone();
                for i in (0..n).filter(|&i| !near[i].is_empty()) {
                    let d = y[i] - mid;
                    let k = (1.0 - (d.y / tall).powi(2)).max(0.0).sqrt();
                    // (only the cloth on the outer side of the hand)
                    let along = d.dot(out);
                    let across = (d - out * along).with_y(0.0).length() / (wide + 0.03);
                    if k <= 0.0 || across >= 1.0 || along < -wide - 0.05 {
                        continue;
                    }
                    let want = (wide + 0.005) * k * (1.0 - across * across).sqrt();
                    if along < want {
                        x[i] += out * (want - along);
                    }
                }
                let y = x.clone();
                for i in (0..n).filter(|&i| !near[i].is_empty() && (y[i] - mid).length() < 0.35 && hold[i] < 0.1) {
                    x[i] = y[i].lerp(near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32, 0.4);
                }
            }
        }
    }
    // (a hem in front of the lap bridges it from thigh to thigh)
    if split.iter().all(|s| *s == 0.0) || c.v.iter().any(|v| v.hang > 0.0) {
        let lap: Vec<(usize, f32)> = (0..n).filter(|&i| !near[i].is_empty()).map(|i| (i, sstep(0.5, 0.0, c.v[i].b.y) * sstep(0.1, 0.5, c.v[i].b.z) * sstep(1.9, 1.3, c.v[i].b.x.abs()) * (1.0 - hold[i]))).filter(|x| x.1 > 0.0 && arm(c.v[x.0].b) < 0.0).collect();
        for _ in 0..(24.0 * (n as f32 / 4000.0).clamp(0.15, 2.5)) as usize {
            let y = x.clone();
            lap.iter().for_each(|&(i, k)| x[i] += up[i] * (near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32 - y[i]).dot(up[i]) * 0.7 * k);
        }
    }
    // (outside the elbow a sleeve goes round the bend, not to a point)
    let elbow: Vec<(usize, f32)> = c.v.iter().enumerate().filter(|(i, v)| v.hang == 0.0 && arm(v.b) > 0.3 && !near[*i].is_empty()).map(|(i, v)| { let (t, a) = super::cut::arm_at(v.b); (i, (1.0 - sstep(0.45, 1.2, (t - super::cut::T_ELBOW).abs())) * (1.0 - sstep(-0.3, 0.5, (a - 1.2).cos())) * (1.0 - hold[i])) }).filter(|x| x.1 > 0.0).collect();
    for _ in 0..(40.0 * (n as f32 / 4000.0).clamp(0.15, 3.0)) as usize {
        let y = x.clone();
        elbow.iter().for_each(|&(i, k)| x[i] = y[i].lerp(near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32, 0.6 * k));
    }
    if n > 1800 {
        wrinkle(c, &mut x, &up, hold, h, seed);
    }
    touch.par_iter_mut().enumerate().with_min_len(1024).for_each(|(i, t)| *t = form.touch(x[i], parts[i], 2));
    for i in 0..n {
        if let Some(t) = &mut touch[i] {
            let want = form.under(t) + h.gap * 0.8;
            if t.d < want && t.d > -0.08 && t.off < 0.02 {
                x[i] += t.n * (want - t.d);
                t.d = want;
            }
        }
        c.v[i].p = mv[i].m.inverse() * (x[i] - mv[i].t);
    }
    touch
}

/// The folds a garment has from being worn: rings that wind round a sleeve at the crook of the elbow and pile up over
/// the cuff, across the back of the knee and over the shoe, slanting from the armpit and the crotch. `up`: outwards.
fn wrinkle(c: &Cloth, x: &mut [Vec3], up: &[Vec3], hold: &[f32], h: &Hand, seed: u64) {
    use super::cut::{arm_at, leg_turn, T_ELBOW};
    let much = 0.0088 * (1.25 - h.stiff).clamp(0.3, 1.2);
    // (soft trousers have hung into their folds by themselves: as many again on top, and they looked crumpled up and
    // pulled straight. Denim is too stiff for it)
    let leg = 0.45 + 0.55 * sstep(0.36, 0.52, h.stiff);
    let s = (seed % 97) as f32;
    // (a fold: a round back, a sharper valley; none of them straight, or like the next)
    let fold = |along: f32, a: f32, k: f32| {
        let t = along + 0.34 * (a + s + k).sin() + 0.17 * (2.0 * a + s * 1.7 + along * 0.8).sin();
        (t * std::f32::consts::PI).sin().abs().sqrt() * (0.65 + 0.35 * (a + t.floor() * 2.4 + s).sin()) - 0.45
    };
    let bell = |d: f32, w: f32| (-(d / w).powi(2)).exp();
    let end = c.v.iter().filter(|v| arm(v.b) > 0.3).map(|v| arm_at(v.b).0).fold(0.0, f32::max);
    let low = c.v.iter().filter(|v| v.hang == 0.0).map(|v| v.b.y).fold(9.0, f32::min);
    for (i, v) in c.v.iter().enumerate().filter(|(_, v)| v.hang == 0.0) {
        let b = v.b;
        let past = arm(b);
        let side = if b.x > 0.0 { 0.0 } else { 2.1 };
        let d = if past > 0.15 {
            let (t, a) = arm_at(b);
            let edge = sstep(0.05, 0.35, end - t);
            let crook = 0.45 + 0.55 * (a - 1.2).cos();
            let mut d = 0.0;
            if end > T_ELBOW + 0.6 {
                d += 1.6 * bell(t - T_ELBOW, 0.85) * crook.max(0.12) * fold((t - T_ELBOW) / 0.52, a, side);
                d += 1.15 * bell(end - 0.95 - t, 0.62) * fold(t / 0.46, a, side + 1.0);
            }
            d += 0.7 * bell(t - 0.75, 0.6) * fold((t + 0.45 * a) / 0.6, a, side + 2.0);
            d * edge * sstep(0.15, 0.6, past)
        } else if b.y < -0.3 && low < -5.0 {
            let a = leg_turn(b);
            let edge = sstep(0.05, 0.4, b.y - low);
            // (0 in front, 1 behind; `a` counts from the outer side)
            let back = 0.5 - 0.5 * a.sin();
            // behind the knee they are pressed together, over it the cloth sags in one or two
            let mut d = 1.7 * leg * bell(b.y + 3.6, 0.95) * (0.22 + 0.78 * back) * fold(b.y / 0.74, a, side);
            // it stacks on the shoe
            d += 2.3 * leg * bell(b.y - low - 0.75, 0.95) * fold(b.y / 0.58, a, side + 1.0);
            // from the crotch they fan out over the thigh, deepest where they start
            let inside = 0.5 - 0.5 * a.cos();
            d += 1.7 * leg * bell(b.y + 0.95, 0.95) * (0.25 + 0.75 * inside) * fold((b.y + 0.75 * a) / 0.85, a * 0.5, side + 2.0);
            // the knee stands out in front, and below it the cloth falls back to the shin: a leg without one is a tube
            let front = (1.0 - back).powi(2);
            // (in soft cloth hardly to be seen, and the long ones not at all: seen in a low sun they were pads down the leg)
            let calm = 0.1 + 0.9 * sstep(0.36, 0.52, h.stiff);
            d += (1.0 * bell(b.y + 3.60, 0.42) - 0.75 * bell(b.y + 4.55, 0.55)) * front * (0.35 + 0.65 * calm);
            // and down the leg run a few long shallow ones, askew
            d += 0.8 * calm * bell(b.y + 3.9, 2.6) * fold((b.y * 0.26 + 1.1 * a) / 1.3, b.y * 0.45, side + 3.0);
            d * edge
        } else if past < -0.05 && b.y > 0.2 {
            // round the waist, and up towards the armpits
            let a = super::cut::turn(b);
            0.95 * bell(b.y - 1.9, 0.9) * (0.35 + 0.65 * a.sin().abs()) * fold((b.y + 0.5 * a.abs()) / 0.62, a, side)
        } else {
            0.0
        };
        x[i] += up[i] * (d * much * (1.0 - hold[i]));
    }
}
