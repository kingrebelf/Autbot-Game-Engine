//! The beams of a soft car, laid out for the processor. A car of 700 nodes has some 5000 beams, stepped 2000 times
//! a second: this loop is most of what a crash costs. The beams stay as they are in [`Beams`] for whoever tunes,
//! bends or lists them; what a step needs of them is kept beside them in blocks of four ([`Fast`]), with the
//! nodes' places and speeds together in one cache line. A block is worked out four beams at a time where the
//! processor can (AVX2 and FMA, looked up once) and one at a time where it cannot, with the same results to rounding.
//!
//! In a step hardly any beam bends or breaks: the blocks only find out which ones would, and those few are then
//! dealt with one by one and written back to the list.

use super::def::BeamKind;
use super::sim::Beam;
use glam::DVec3;
use std::ops::{Deref, DerefMut};

/// The beams of a car. Changing them through this makes the solver lay them out again before its next step.
#[derive(Default)]
pub struct Beams {
    list: Vec<Beam>,
    fast: Fast,
    dirty: bool,
}

impl Deref for Beams {
    type Target = Vec<Beam>;
    fn deref(&self) -> &Vec<Beam> {
        &self.list
    }
}

impl DerefMut for Beams {
    fn deref_mut(&mut self) -> &mut Vec<Beam> {
        self.dirty = true;
        &mut self.list
    }
}

impl From<Vec<Beam>> for Beams {
    fn from(list: Vec<Beam>) -> Beams {
        Beams { list, fast: Fast::default(), dirty: true }
    }
}

/// Four beams. Spring and damping rates pushed together (`kp`, `cp`) and pulled apart (`kn`, `cn` are the pushed
/// ones: a beam shorter than its rest length has a negative stretch). Beams that broke have no rates left.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
struct Block {
    rest: [f64; 4],
    kp: [f32; 4],
    kn: [f32; 4],
    cp: [f32; 4],
    cn: [f32; 4],
    /// spring force that bends it, and force that breaks it
    deform: [f32; 4],
    strength: [f32; 4],
    a: [u32; 4],
    b: [u32; 4],
}

/// A node's place and speed (the fourth numbers are not used).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(64))]
struct Node {
    x: [f64; 4],
    v: [f64; 4],
}

/// A beam past one of its limits in this step: its place, and the forces it had.
#[derive(Clone, Copy, Debug)]
struct Flag {
    at: u32,
    spring: f32,
    force: f32,
}

#[derive(Default)]
struct Fast {
    blocks: Vec<Block>,
    /// which beam a place (block x 4 + lane) holds (`NONE`: padding), and the other way round
    beam_at: Vec<u32>,
    place: Vec<u32>,
    /// beams with stops, worked out one by one
    bounded: Vec<u32>,
    nodes: Vec<Node>,
    force: Vec<[f64; 4]>,
    flags: Vec<Flag>,
}

const NONE: u32 = u32::MAX;

/// What a step did to the beams.
#[derive(Default)]
pub struct Outcome {
    /// work done bending them, joules
    pub bent: f64,
    pub broke: Vec<u32>,
}

impl Fast {
    fn build(&mut self, beams: &[Beam]) {
        self.blocks.clear();
        self.beam_at.clear();
        self.bounded.clear();
        self.place = vec![NONE; beams.len()];
        let still = Block { rest: [0.0; 4], kp: [0.0; 4], kn: [0.0; 4], cp: [0.0; 4], cn: [0.0; 4], deform: [f32::INFINITY; 4], strength: [f32::INFINITY; 4], a: [0; 4], b: [0; 4] };
        for (i, b) in beams.iter().enumerate() {
            if b.broken {
                continue;
            }
            if b.kind == BeamKind::Bounded {
                self.bounded.push(i as u32);
                continue;
            }
            let at = self.beam_at.len();
            if at % 4 == 0 {
                self.blocks.push(still);
            }
            self.beam_at.push(i as u32);
            self.place[i] = at as u32;
            let (bl, l) = (self.blocks.last_mut().unwrap(), at % 4);
            (bl.a[l], bl.b[l]) = (b.a, b.b);
            bl.rest[l] = b.rest;
            (bl.kn[l], bl.cn[l]) = (b.k as f32, b.c as f32);
            (bl.kp[l], bl.cp[l]) = match b.kind {
                BeamKind::Anisotropic => (b.k_exp as f32, b.c_exp as f32),
                BeamKind::Support => (0.0, 0.0),
                _ => (b.k as f32, b.c as f32),
            };
            bl.deform[l] = if b.kind == BeamKind::Hydro || b.k <= 0.0 { f32::INFINITY } else { b.deform as f32 };
            bl.strength[l] = b.strength as f32;
        }
        self.beam_at.resize(self.blocks.len() * 4, NONE);
    }

    /// A broken beam stops pulling.
    fn kill(&mut self, beam: usize) {
        let at = self.place[beam];
        if at == NONE {
            return;
        }
        let (bl, l) = (&mut self.blocks[at as usize / 4], at as usize % 4);
        (bl.kp[l], bl.kn[l], bl.cp[l], bl.cn[l]) = (0.0, 0.0, 0.0, 0.0);
        (bl.deform[l], bl.strength[l]) = (f32::INFINITY, f32::INFINITY);
    }
}

impl Beams {
    /// Set a beam's rest length from now on (steering).
    pub fn set_rest(&mut self, beam: usize, rest: f64) {
        let Some(b) = self.list.get_mut(beam) else { return };
        b.rest = rest;
        if !self.dirty && self.fast.place[beam] != NONE {
            let at = self.fast.place[beam] as usize;
            self.fast.blocks[at / 4].rest[at % 4] = rest;
        }
    }

    /// Break a beam.
    pub fn snap(&mut self, beam: usize) {
        self.list[beam].broken = true;
        if !self.dirty {
            self.fast.kill(beam);
        }
    }

    /// One step: what every beam does to its nodes goes into `f`; those past their limits bend or break.
    pub fn step(&mut self, x: &[DVec3], v: &[DVec3], f: &mut [DVec3]) -> Outcome {
        let mut out = Outcome::default();
        if self.dirty {
            self.fast.build(&self.list);
            self.dirty = false;
        }
        let s = &mut self.fast;
        s.nodes.clear();
        s.nodes.extend(x.iter().zip(v).map(|(x, v)| Node { x: [x.x, x.y, x.z, 0.0], v: [v.x, v.y, v.z, 0.0] }));
        s.force.clear();
        s.force.resize(x.len(), [0.0; 4]);
        s.flags.clear();
        run(&s.blocks, &s.nodes, &mut s.force, &mut s.flags);
        for k in &s.bounded {
            let b = &mut self.list[*k as usize];
            if !b.broken && bounded(b, x, v, &mut s.force) {
                out.broke.push(*k);
            }
        }
        for (f, a) in f.iter_mut().zip(&s.force) {
            *f += DVec3::new(a[0], a[1], a[2]);
        }
        for i in 0..s.flags.len() {
            let fl = s.flags[i];
            let bi = s.beam_at[fl.at as usize];
            if bi == NONE {
                continue;
            }
            let b = &mut self.list[bi as usize];
            let fs = fl.spring as f64;
            let kk = if b.kind == BeamKind::Anisotropic && fs > 0.0 { b.k_exp } else { b.k };
            if fs.abs() > b.deform && b.kind != BeamKind::Hydro && kk > 0.0 {
                // perfectly plastic: the rest length follows, and the force it yields at stays where it was, so a
                // crumpled zone keeps only the elastic energy of its yield force and does not spring back
                let shift = (fs.abs() - b.deform) / kk * fs.signum();
                b.rest += shift;
                s.blocks[fl.at as usize / 4].rest[fl.at as usize % 4] = b.rest;
                // work done bending it: the yield force over the distance it gave
                out.bent += b.deform * shift.abs();
                if b.rest0 > 0.0 && ((b.rest0 - b.rest) / b.rest0 > b.deform_limit || (b.rest - b.rest0) / b.rest0 > b.deform_limit_exp) {
                    b.broken = true;
                }
            }
            if (fl.force as f64).abs() > b.strength {
                b.broken = true;
            }
            if b.broken {
                s.kill(bi as usize);
                out.broke.push(bi);
            }
        }
        out
    }

    /// The force in a beam (N, positive = pulled) with its nodes where they are.
    pub fn force(&self, beam: usize, x: &[DVec3], v: &[DVec3]) -> f64 {
        let b = &self.list[beam];
        if b.broken {
            return 0.0;
        }
        let d = x[b.b as usize] - x[b.a as usize];
        let l = d.length();
        let vr = (v[b.b as usize] - v[b.a as usize]).dot(d) / l.max(1e-9);
        let s = l - b.rest;
        match b.kind {
            BeamKind::Bounded => stops(b, l, vr).0,
            BeamKind::Anisotropic if s > 0.0 => b.k_exp * s + b.c_exp * vr,
            BeamKind::Support if s > 0.0 => 0.0,
            _ => b.k * s + b.c * vr,
        }
    }
}

/// A beam with stops, at length `l` and parting at `vr`: a damper (bump, rebound; slow and fast) with its own spring,
/// and stiff at the bounds. Returns the force, and the damper's share of it.
#[inline]
fn stops(b: &Beam, l: f64, vr: f64) -> (f64, f64) {
    let s = vr.abs();
    let (c, fast) = if vr < 0.0 { (b.c, b.c_fast) } else { (b.c_reb, b.c_reb_fast) };
    let damp = if s < b.split || s < 1e-9 { c * vr } else { (c * b.split + fast * (s - b.split)) * vr.signum() };
    let mut fo = b.k * (l - b.rest) + damp;
    if l < b.short {
        fo += b.lim_k * (l - b.short) + if vr > 0.0 { b.lim_c_reb } else { b.lim_c } * vr;
    } else if l > b.long {
        fo += b.lim_k * (l - b.long) + if vr > 0.0 { b.lim_c_reb } else { b.lim_c } * vr;
    }
    (fo, damp)
}

/// Step a beam with stops; true if it broke.
fn bounded(b: &mut Beam, x: &[DVec3], v: &[DVec3], f: &mut [[f64; 4]]) -> bool {
    let (ia, ib) = (b.a as usize, b.b as usize);
    let d = x[ib] - x[ia];
    let l = d.length();
    if l < 1e-9 {
        return false;
    }
    let dir = d / l;
    let (force, damp) = stops(b, l, (v[ib] - v[ia]).dot(dir));
    // a shock absorber's damping does not snap it (only its spring and its stops count), or a car that
    // drops onto its rear wheels after a front crash would shed them
    if (force - damp).abs() > b.strength {
        b.broken = true;
        return true;
    }
    let p = dir * force;
    for (k, p) in p.to_array().into_iter().enumerate() {
        f[ia][k] += p;
        f[ib][k] -= p;
    }
    false
}

fn run(blocks: &[Block], nodes: &[Node], force: &mut [[f64; 4]], flags: &mut Vec<Flag>) {
    // (every place in the blocks was made from a beam of this car: checked once here, not at every load)
    assert!(nodes.len() == force.len() && !nodes.is_empty() || blocks.is_empty());
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
        // SAFETY: the processor has both, and the nodes are checked inside
        unsafe { avx(blocks, nodes, force, flags) };
        return;
    }
    plain(blocks, nodes, force, flags);
}

/// One beam at a time.
fn plain(blocks: &[Block], nodes: &[Node], force: &mut [[f64; 4]], flags: &mut Vec<Flag>) {
    for (bi, bl) in blocks.iter().enumerate() {
        for l in 0..4 {
            let (ia, ib) = (bl.a[l] as usize, bl.b[l] as usize);
            let (a, b) = (&nodes[ia], &nodes[ib]);
            let d = [b.x[0] - a.x[0], b.x[1] - a.x[1], b.x[2] - a.x[2]];
            let w = [b.v[0] - a.v[0], b.v[1] - a.v[1], b.v[2] - a.v[2]];
            let l2 = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).max(1e-20);
            let len = l2.sqrt();
            let inv = 1.0 / len;
            let vr = (d[0] * w[0] + d[1] * w[1] + d[2] * w[2]) * inv;
            let s = len - bl.rest[l];
            let (k, c) = if s > 0.0 { (bl.kp[l], bl.cp[l]) } else { (bl.kn[l], bl.cn[l]) };
            let fs = k as f64 * s;
            let mut fo = fs + c as f64 * vr;
            let (fs4, fo4) = (fs as f32, fo as f32);
            let snap = fo4.abs() > bl.strength[l];
            if snap || fs4.abs() > bl.deform[l] {
                flags.push(Flag { at: (bi * 4 + l) as u32, spring: fs4, force: fo4 });
                if snap {
                    fo = 0.0;
                }
            }
            let fo = fo * inv;
            for k in 0..3 {
                force[ia][k] += d[k] * fo;
                force[ib][k] -= d[k] * fo;
            }
        }
    }
}

/// Four beams at a time.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn avx(blocks: &[Block], nodes: &[Node], force: &mut [[f64; 4]], flags: &mut Vec<Flag>) {
    use std::arch::x86_64::*;
    #[inline]
    #[target_feature(enable = "avx2,fma")]
    fn turn(r: [__m256d; 4]) -> [__m256d; 4] {
        let (a, b) = (_mm256_unpacklo_pd(r[0], r[1]), _mm256_unpackhi_pd(r[0], r[1]));
        let (c, d) = (_mm256_unpacklo_pd(r[2], r[3]), _mm256_unpackhi_pd(r[2], r[3]));
        [_mm256_permute2f128_pd::<0x20>(a, c), _mm256_permute2f128_pd::<0x20>(b, d), _mm256_permute2f128_pd::<0x31>(a, c), _mm256_permute2f128_pd::<0x31>(b, d)]
    }
    let n = nodes.len();
    let (half, three) = (_mm256_set1_pd(0.5), _mm256_set1_pd(1.5));
    let sign = _mm_set1_ps(-0.0);
    for (bi, bl) in blocks.iter().enumerate() {
        let (ia, ib) = (bl.a.map(|i| i as usize), bl.b.map(|i| i as usize));
        assert!(ia.iter().chain(&ib).all(|i| *i < n));
        // SAFETY: every index was just checked, `force` is as long as `nodes` (checked by `run`), and the loads and
        // stores are of whole [f64; 4] or [f32; 4]
        unsafe {
            let load = |p: &[f64; 4]| _mm256_loadu_pd(p.as_ptr());
            let four = |p: &[f32; 4]| _mm_loadu_ps(p.as_ptr());
            let (mut d, mut w) = ([_mm256_setzero_pd(); 4], [_mm256_setzero_pd(); 4]);
            for l in 0..4 {
                let (a, b) = (nodes.get_unchecked(ia[l]), nodes.get_unchecked(ib[l]));
                d[l] = _mm256_sub_pd(load(&b.x), load(&a.x));
                w[l] = _mm256_sub_pd(load(&b.v), load(&a.v));
            }
            let (e, w) = (turn(d), turn(w));
            let l2 = _mm256_fmadd_pd(e[0], e[0], _mm256_fmadd_pd(e[1], e[1], _mm256_mul_pd(e[2], e[2])));
            let l2 = _mm256_max_pd(l2, _mm256_set1_pd(1e-20));
            // 1 / length: twelve bits from the processor's table, then Newton's rule twice more than doubles them each time
            let mut inv = _mm256_cvtps_pd(_mm_rsqrt_ps(_mm256_cvtpd_ps(l2)));
            for _ in 0..2 {
                let t = _mm256_mul_pd(_mm256_mul_pd(half, l2), _mm256_mul_pd(inv, inv));
                inv = _mm256_mul_pd(inv, _mm256_sub_pd(three, t));
            }
            let len = _mm256_mul_pd(l2, inv);
            let vr = _mm256_mul_pd(inv, _mm256_fmadd_pd(e[0], w[0], _mm256_fmadd_pd(e[1], w[1], _mm256_mul_pd(e[2], w[2]))));
            let s = _mm256_sub_pd(len, load(&bl.rest));
            // (the sign of the stretch picks the rates)
            let push = _mm256_cvtpd_ps(s);
            let k = _mm256_cvtps_pd(_mm_blendv_ps(four(&bl.kp), four(&bl.kn), push));
            let c = _mm256_cvtps_pd(_mm_blendv_ps(four(&bl.cp), four(&bl.cn), push));
            let fs = _mm256_mul_pd(k, s);
            let mut fo = _mm256_fmadd_pd(c, vr, fs);
            let (fs4, fo4) = (_mm256_cvtpd_ps(fs), _mm256_cvtpd_ps(fo));
            let snap = _mm_cmpgt_ps(_mm_andnot_ps(sign, fo4), four(&bl.strength));
            let bend = _mm_cmpgt_ps(_mm_andnot_ps(sign, fs4), four(&bl.deform));
            let past = _mm_movemask_ps(_mm_or_ps(snap, bend));
            if past != 0 {
                let (mut spring, mut all) = ([0f32; 4], [0f32; 4]);
                _mm_storeu_ps(spring.as_mut_ptr(), fs4);
                _mm_storeu_ps(all.as_mut_ptr(), fo4);
                for l in (0..4).filter(|l| past >> l & 1 != 0) {
                    flags.push(Flag { at: (bi * 4 + l) as u32, spring: spring[l], force: all[l] });
                }
                fo = _mm256_andnot_pd(_mm256_castsi256_pd(_mm256_cvtepi32_epi64(_mm_castps_si128(snap))), fo);
            }
            let fo = _mm256_mul_pd(fo, inv);
            // back to a force for each beam: its own direction times its number
            let each = [_mm256_permute4x64_pd::<0x00>(fo), _mm256_permute4x64_pd::<0x55>(fo), _mm256_permute4x64_pd::<0xaa>(fo), _mm256_permute4x64_pd::<0xff>(fo)];
            for l in 0..4 {
                let p = force.get_unchecked_mut(ia[l]).as_mut_ptr();
                _mm256_storeu_pd(p, _mm256_fmadd_pd(d[l], each[l], _mm256_loadu_pd(p)));
                let p = force.get_unchecked_mut(ib[l]).as_mut_ptr();
                _mm256_storeu_pd(p, _mm256_fnmadd_pd(d[l], each[l], _mm256_loadu_pd(p)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tangle of beams of every kind, some about to bend or break.
    fn tangle(n: usize, m: usize) -> (Vec<Beam>, Vec<DVec3>, Vec<DVec3>) {
        let mut seed = 7u64;
        let mut r = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / (1u64 << 31) as f64
        };
        let x: Vec<DVec3> = (0..n).map(|_| DVec3::new(r() * 2.0 + 900.0, r() * 1.5, r() * 4.5 - 700.0)).collect();
        let v = (0..n).map(|_| DVec3::new(r() - 0.5, r() - 0.5, r() + 20.0)).collect();
        let kinds = [BeamKind::Normal, BeamKind::Normal, BeamKind::Anisotropic, BeamKind::Support, BeamKind::Bounded, BeamKind::Hydro, BeamKind::Pressured];
        let beams = (0..m)
            .map(|i| {
                let a = (r() * n as f64) as usize % n;
                let b = (a + 1 + (r() * (n - 1) as f64) as usize % (n - 1)) % n;
                let l = x[a].distance(x[b]);
                let rest = l * (0.995 + 0.01 * r());
                Beam {
                    a: a as u32, b: b as u32, kind: kinds[i % kinds.len()], k: 1.0e6 * (0.1 + r()), c: 100.0 * r(), rest, rest0: rest,
                    deform: 1.0e3 + 2.0e4 * r(), strength: 5.0e3 + 4.0e4 * r(), short: l * 0.99, long: l * 1.004, lim_k: 1.0e6, lim_c: 50.0, lim_c_reb: 70.0,
                    c_reb: 90.0, c_fast: 40.0, c_reb_fast: 30.0, split: 0.1, k_exp: 5.0e5, c_exp: 20.0, deform_limit: 0.5, deform_limit_exp: 0.5,
                    broken: i % 50 == 0, group: 0, passive: false,
                }
            })
            .collect();
        (beams, x, v)
    }

    #[test]
    fn four_at_a_time_is_the_same_as_one() {
        let (list, x, v) = tangle(60, 999);
        let mut fast = Fast::default();
        fast.build(&list);
        fast.nodes = x.iter().zip(&v).map(|(x, v)| Node { x: [x.x, x.y, x.z, 0.0], v: [v.x, v.y, v.z, 0.0] }).collect();
        let (mut f0, mut f1) = (vec![[0.0; 4]; 60], vec![[0.0; 4]; 60]);
        let (mut g0, mut g1) = (vec![], vec![]);
        plain(&fast.blocks, &fast.nodes, &mut f0, &mut g0);
        run(&fast.blocks, &fast.nodes, &mut f1, &mut g1);
        for (a, b) in f0.iter().zip(&f1) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-3, "{a:?} {b:?}");
            }
        }
        assert!(!g0.is_empty() && g0.len() == g1.len() && g0.iter().zip(&g1).all(|(a, b)| a.at == b.at && (a.force - b.force).abs() < 0.1));
    }

    #[test]
    fn limits_bend_and_break() {
        let (list, x, v) = tangle(60, 999);
        // what each should do, by the rules
        let want: Vec<(bool, f64)> = list
            .iter()
            .map(|b| {
                let l = x[b.a as usize].distance(x[b.b as usize]);
                let s = l - b.rest;
                let one = Beams::from(vec![b.clone()]);
                let force = one.force(0, &x, &v);
                let fs = match b.kind { BeamKind::Anisotropic if s > 0.0 => b.k_exp * s, BeamKind::Support if s > 0.0 => 0.0, BeamKind::Hydro | BeamKind::Bounded => 0.0, _ => b.k * s };
                let k = if b.kind == BeamKind::Anisotropic && s > 0.0 { b.k_exp } else { b.k };
                let rest = if fs.abs() > b.deform && !b.broken { b.rest + (fs.abs() - b.deform) / k * fs.signum() } else { b.rest };
                (b.broken || (b.kind != BeamKind::Bounded && force.abs() > b.strength), rest)
            })
            .collect();
        let mut beams = Beams::from(list);
        let mut f = vec![DVec3::ZERO; 60];
        let out = beams.step(&x, &v, &mut f);
        assert!(!out.broke.is_empty() && out.bent > 0.0);
        for (i, (b, w)) in beams.iter().zip(&want).enumerate() {
            if b.kind != BeamKind::Bounded {
                assert_eq!(b.broken, w.0, "beam {i}");
                assert!((b.rest - w.1).abs() < 1e-7, "beam {i}: {} {}", b.rest, w.1);
            }
        }
        // forces between nodes cancel out
        let sum: DVec3 = f.iter().sum();
        assert!(sum.length() < 1e-5, "{sum}");
        // a second step at the same place: nothing bends twice
        let again = beams.step(&x, &v, &mut f);
        assert!(again.bent < out.bent * 1e-3, "{} then {}", out.bent, again.bent);
    }

    #[test]
    fn a_change_reaches_the_solver() {
        let (list, x, v) = tangle(20, 1);
        let mut b = list[0].clone();
        (b.kind, b.broken, b.deform, b.strength) = (BeamKind::Normal, false, f64::MAX, f64::MAX);
        let mut beams = Beams::from(vec![b]);
        let pull = |beams: &mut Beams| {
            let mut f = vec![DVec3::ZERO; 20];
            beams.step(&x, &v, &mut f);
            f[beams[0].a as usize].length()
        };
        let one = pull(&mut beams);
        (beams[0].k, beams[0].c) = (beams[0].k * 2.0, beams[0].c * 2.0);
        assert!((pull(&mut beams) / one - 2.0).abs() < 1e-4);
        let rest = beams[0].rest;
        beams.set_rest(0, rest + 0.1);
        assert!((pull(&mut beams) - beams.force(0, &x, &v).abs()).abs() < 1e-1);
        beams.snap(0);
        assert_eq!(pull(&mut beams), 0.0);
    }
}
