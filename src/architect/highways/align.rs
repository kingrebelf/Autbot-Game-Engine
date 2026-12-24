//! From a routed path to a road that can be driven at speed: smooth bends, a smooth profile, banking.
//!
//! Both the plan and the profile are fitted, not drawn: the plan is the path bent as little as its tightest-bend rule
//! needs, so curvature builds up and dies away gradually as a surveyor's spirals make it do; the profile is the
//! one nearest the ground that keeps the grade and never crests so sharply that a car at the design speed goes light.

use super::Kind;
use crate::architect::geom;
use glam::Vec2;

/// Solve A x = b for a symmetric positive band matrix with two bands above the diagonal (A given as [d, e, f] rows).
/// The factor is kept so that many right-hand sides are cheap.
pub struct Band {
    d: Vec<f64>,
    l1: Vec<f64>,
    l2: Vec<f64>,
}

impl Band {
    pub fn new(a: &[[f64; 3]]) -> Band {
        let n = a.len();
        let (mut d, mut l1, mut l2) = (vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        for i in 0..n {
            let mut v = a[i][0];
            if i >= 1 {
                v -= l1[i - 1] * l1[i - 1] * d[i - 1];
            }
            if i >= 2 {
                v -= l2[i - 2] * l2[i - 2] * d[i - 2];
            }
            d[i] = v.max(1e-12);
            if i + 1 < n {
                let mut e = a[i][1];
                if i >= 1 {
                    e -= l1[i - 1] * d[i - 1] * l2[i - 1];
                }
                l1[i] = e / d[i];
            }
            if i + 2 < n {
                l2[i] = a[i][2] / d[i];
            }
        }
        Band { d, l1, l2 }
    }

    pub fn solve(&self, b: &mut [f64]) {
        let n = self.d.len();
        for i in 0..n {
            if i >= 1 {
                b[i] -= self.l1[i - 1] * b[i - 1];
            }
            if i >= 2 {
                b[i] -= self.l2[i - 2] * b[i - 2];
            }
        }
        for i in (0..n).rev() {
            b[i] /= self.d[i];
            if i + 1 < n {
                b[i] -= self.l1[i] * b[i + 1];
            }
            if i + 2 < n {
                b[i] -= self.l2[i] * b[i + 2];
            }
        }
    }
}

/// Add w (x[i-1] - 2 x[i] + x[i+1])^2 to a band matrix.
fn add_bend(a: &mut [[f64; 3]], i: usize, w: f64) {
    a[i - 1][0] += w;
    a[i][0] += 4.0 * w;
    a[i + 1][0] += w;
    a[i - 1][1] -= 2.0 * w;
    a[i][1] -= 2.0 * w;
    a[i - 1][2] += w;
}

/// How an end of a road is held: where it is, and which way the road leaves it (into the road), if that is fixed.
#[derive(Clone, Copy, Debug)]
pub struct End {
    pub p: Vec2,
    pub dir: Option<Vec2>,
    /// straight for this far before it may bend
    pub straight: f32,
    /// tightest bend allowed close to this end, where cars slow down for a junction (0 = as anywhere)
    pub near: f32,
}

/// Signed curvature (1/m, positive turning right as seen from above with z south) at each point.
pub fn curvature(p: &[Vec2]) -> Vec<f32> {
    let n = p.len();
    let mut k = vec![0.0; n];
    for i in 1..n.saturating_sub(1) {
        let (a, b) = (p[i] - p[i - 1], p[i + 1] - p[i]);
        let l = 0.5 * (a.length() + b.length());
        k[i] = a.perp_dot(b).atan2(a.dot(b)) / l.max(1e-3);
    }
    if n > 2 {
        k[0] = k[1];
        k[n - 1] = k[n - 2];
    }
    k
}

/// Bend a path as little as it takes for every bend to be at least `rmin` wide. Returns points about `ds` apart, and
/// how near the tightest one came to that (1 = all are as wide as they should be).
pub fn plan_line(path: &[Vec2], a: End, b: End, rmin: f32, straight: bool, ds: f32) -> (Vec<Vec2>, f32) {
    let mut path = path.to_vec();
    path[0] = a.p;
    *path.last_mut().unwrap() = b.p;
    // the ends run straight out along their headings
    let guide = |path: &mut Vec<Vec2>, e: End, r: f32| {
        let Some(d) = e.dir else { return };
        let out = e.p + d.normalize_or_zero() * (e.straight + r * 0.35);
        // drop what the straight passes by
        let mut k = 1;
        while k + 1 < path.len() && (path[k] - e.p).dot(d) < e.straight + r * 0.7 && path[k].distance(e.p) < 2.5 * (e.straight + r) {
            k += 1;
        }
        path.drain(1..k);
        path.insert(1, out);
    };
    let near = |e: End| if e.near > 0.0 { e.near.min(rmin) } else { rmin };
    guide(&mut path, a, near(a).min(120.0));
    path.reverse();
    guide(&mut path, b, near(b).min(120.0));
    path.reverse();
    let len = geom::poly_len(&path);
    // tightest bend allowed at a distance along the road
    let allowed = |s: f32, l: f32| {
        let one = |s: f32, e: End| near(e) + (rmin - near(e)) * ((s - e.straight - 45.0) / (rmin * 0.5 + 40.0)).clamp(0.0, 1.0);
        one(s, a).min(one(l - s, b))
    };
    let n = ((len / ds).ceil() as usize).max(4);
    let mut q = geom::resample(&path, len / n as f32);
    let base = |r: f32| {
        if straight {
            // straights stay straight; only their corners are eased
            (r as f64 * 0.25 / ds as f64).max(1.0).powi(2)
        } else {
            // waves shorter than a few bends are ironed out
            let l0 = (r as f64 * 2.2).clamp(3.0 * ds as f64, 900.0);
            (l0 / (std::f64::consts::TAU * ds as f64)).powi(4).max(0.05)
        }
    };
    let mut lam: Vec<f64> = (0..q.len()).map(|i| base(allowed(i as f32 * ds, len))).collect();
    let mut out = q.clone();
    let mut worst = f32::MAX;
    for round in 0..70 {
        let n = q.len();
        let mut m = vec![[1.0f64, 0.0, 0.0]; n];
        let mut bx: Vec<f64> = q.iter().map(|p| p.x as f64).collect();
        let mut bz: Vec<f64> = q.iter().map(|p| p.y as f64).collect();
        let pin = 1e9;
        let mut hold = |i: usize, p: Vec2| {
            m[i][0] = pin;
            bx[i] = p.x as f64 * pin;
            bz[i] = p.y as f64 * pin;
        };
        hold(0, a.p);
        hold(n - 1, b.p);
        for (e, rev) in [(a, false), (b, true)] {
            if let Some(d) = e.dir {
                let d = d.normalize_or_zero();
                let c = ((e.straight / ds).floor() as usize).max(1).min(n / 3);
                for k in 1..=c {
                    hold(if rev { n - 1 - k } else { k }, e.p + d * (k as f32 * ds));
                }
            }
        }
        for i in 1..n - 1 {
            add_bend(&mut m, i, lam[i]);
        }
        let f = Band::new(&m);
        f.solve(&mut bx);
        f.solve(&mut bz);
        out = bx.iter().zip(&bz).map(|(x, z)| Vec2::new(*x as f32, *z as f32)).collect();
        // where is it still too tight? stiffen there
        let kap = curvature(&out);
        let total = (n - 1) as f32 * ds;
        let mut bad = vec![0.0f32; n];
        worst = f32::MAX;
        for i in 1..n - 1 {
            // over two steps, so that a single short step does not count
            let k = (kap[i] + 0.5 * (kap[i - 1] + kap[i + 1])) * 0.5;
            let r = 1.0 / k.abs().max(1e-6);
            let want = allowed(i as f32 * ds, total);
            worst = worst.min(r / want);
            bad[i] = (want * 1.03 / r).min(3.0);
        }
        if worst >= 1.0 || round == 69 {
            break;
        }
        let mut grow = vec![1.0f64; n];
        for i in 1..n - 1 {
            if bad[i] > 1.0 {
                let reach = ((allowed(i as f32 * ds, total) * 0.6 / ds).ceil() as usize).clamp(1, 60);
                for j in i.saturating_sub(reach)..=(i + reach).min(n - 1) {
                    let w = 1.0 - (j as f64 - i as f64).abs() / (reach + 1) as f64;
                    grow[j] = grow[j].max(1.0 + (bad[i] as f64 - 0.7) * 1.1 * w);
                }
            }
        }
        for (l, g) in lam.iter_mut().zip(&grow) {
            *l = (*l * g).min(1e9);
        }
        // hold the ends' share of the path to the line it took, so that the spacing stays even
        if round % 8 == 7 {
            let l = geom::poly_len(&out);
            let k = ((l / ds).round() as usize).max(4);
            if k.abs_diff(n) > n / 40 {
                let nq = geom::resample(&out, l / k as f32);
                let scale = (n - 1) as f32 / (nq.len() - 1) as f32;
                lam = (0..nq.len()).map(|i| lam[((i as f32 * scale) as usize).min(n - 1)]).collect();
                q = nq;
            }
        }
    }
    (out, worst)
}

/// A height the profile must meet, or keep above or below.
#[derive(Clone, Copy, Debug)]
pub enum Hold {
    At(f32),
    Above(f32),
    Below(f32),
}

pub struct ProfileRules {
    pub grade: f32,
    /// sharpest crest and hollow, metres of radius
    pub crest_m: f32,
    pub sag_m: f32,
}

impl ProfileRules {
    pub fn of(k: &Kind) -> ProfileRules {
        // at the design speed a crest takes no more than a third of a car's weight off its wheels, and drivers see
        // over it; a hollow presses half as much again
        let v = k.speed_kmh / 3.6;
        ProfileRules { grade: k.grade_pct / 100.0, crest_m: (v * v / (9.81 * 0.17)).max(35.0), sag_m: (v * v / (9.81 * 0.24)).max(30.0) }
    }
}

/// Fit heights along a line of points `ds` apart to the ground. `holds` are (index, hold); `lead`, if given, is the slope
/// the road starts or ends with. Alternating projections with the band solver (ADMM). Returns heights and the
/// steepest grade reached.
pub fn profile(ground: &[f32], water: &[f32], ds: f32, r: &ProfileRules, bridges: bool, holds: &[(usize, Hold)], lead: [Option<f32>; 2]) -> (Vec<f32>, f32) {
    let n = ground.len();
    if n < 3 {
        return (ground.to_vec(), 0.0);
    }
    let ds = ds as f64;
    let mean = ground.iter().map(|h| *h as f64).sum::<f64>() / n as f64;
    let (mut lo, mut hi) = (vec![f64::MIN; n], vec![f64::MAX; n]);
    for i in 0..n {
        if ground[i] < water[i] {
            // over the water by a boat's height where it is wide, or just above floods in a brook
            let run = (0..n).skip(i).take_while(|j| ground[*j] < water[*j]).count() + (0..i).rev().take_while(|j| ground[*j] < water[*j]).count();
            let clear = if bridges { (1.6 + run as f64 * ds * 0.05).min(6.0) } else { 0.2 };
            lo[i] = water[i] as f64 + clear - mean;
        } else {
            lo[i] = water[i] as f64 + 0.7 - mean;
        }
    }
    let mut w = vec![0.02f64; n];
    let mut target: Vec<f64> = ground.iter().zip(water).map(|(h, wl)| h.max(*wl) as f64 - mean).collect();
    let mut pinned = vec![false; n];
    for (i, h) in holds {
        let i = (*i).min(n - 1);
        match *h {
            Hold::At(y) => {
                w[i] = 1e5;
                target[i] = y as f64 - mean;
                pinned[i] = true;
                (lo[i], hi[i]) = (f64::MIN, f64::MAX);
            }
            Hold::Above(y) => lo[i] = lo[i].max(y as f64 - mean),
            Hold::Below(y) => hi[i] = hi[i].min(y as f64 - mean),
        }
    }
    for i in 0..n {
        // a floor beside a pin the pin cannot climb to in time gives way to the pin
        if hi[i] < lo[i] {
            lo[i] = hi[i];
        }
    }
    let g = r.grade as f64 * ds;
    let (crest, sag) = (ds * ds / r.crest_m as f64, ds * ds / r.sag_m as f64);
    let (r1, r2, r3) = (0.6f64, 0.6 * (g / crest).powi(2).clamp(4.0, 4000.0), 0.3f64);
    let free = target.clone();
    let mut y = target.clone();
    // far from the ground it may as well be a bridge: the pull of the ground stops growing there
    for outer in 0..4 {
        let ww: Vec<f64> = (0..n).map(|i| if pinned[i] { w[i] } else { w[i] / (1.0f64).max(((y[i] - free[i]).abs() / 4.0).powf(if outer == 0 { 0.0 } else { 1.0 })) }).collect();
        let mut a: Vec<[f64; 3]> = (0..n).map(|i| [ww[i] + if lo[i] > f64::MIN || hi[i] < f64::MAX { r3 } else { 0.0 } + 1e-9, 0.0, 0.0]).collect();
        for i in 0..n - 1 {
            a[i][0] += r1;
            a[i + 1][0] += r1;
            a[i][1] -= r1;
        }
        for i in 1..n - 1 {
            add_bend(&mut a, i, r2);
        }
        for (e, l) in lead.iter().enumerate() {
            if l.is_some() {
                let i = if e == 0 { 0 } else { n - 2 };
                a[i][0] += 1e4;
                a[i + 1][0] += 1e4;
                a[i][1] -= 1e4;
            }
        }
        let f = Band::new(&a);
        let (mut z1, mut u1) = (vec![0.0; n - 1], vec![0.0; n - 1]);
        let (mut z2, mut u2) = (vec![0.0; n], vec![0.0; n]);
        let (mut z3, mut u3) = (y.clone(), vec![0.0; n]);
        for it in 0..500 {
            let mut b: Vec<f64> = (0..n).map(|i| ww[i] * target[i] + if lo[i] > f64::MIN || hi[i] < f64::MAX { r3 * (z3[i] - u3[i]) } else { 0.0 }).collect();
            for i in 0..n - 1 {
                let v = r1 * (z1[i] - u1[i]);
                b[i] -= v;
                b[i + 1] += v;
            }
            for i in 1..n - 1 {
                let v = r2 * (z2[i] - u2[i]);
                b[i - 1] += v;
                b[i] -= 2.0 * v;
                b[i + 1] += v;
            }
            for (e, l) in lead.iter().enumerate() {
                if let Some(s) = l {
                    let i = if e == 0 { 0 } else { n - 2 };
                    let v = 1e4 * *s as f64 * ds;
                    b[i] -= v;
                    b[i + 1] += v;
                }
            }
            f.solve(&mut b);
            y = b;
            let mut miss = 0.0f64;
            const OVER: f64 = 1.6;
            for i in 0..n - 1 {
                let v = y[i + 1] - y[i];
                let vh = OVER * v + (1.0 - OVER) * z1[i];
                z1[i] = (vh + u1[i]).clamp(-g, g);
                u1[i] += vh - z1[i];
                miss = miss.max((v.abs() - g) / g);
            }
            for i in 1..n - 1 {
                let v = y[i - 1] - 2.0 * y[i] + y[i + 1];
                let vh = OVER * v + (1.0 - OVER) * z2[i];
                z2[i] = (vh + u2[i]).clamp(-crest, sag);
                u2[i] += vh - z2[i];
                miss = miss.max((-v - crest) / crest * 0.3).max((v - sag) / sag * 0.3);
            }
            for i in 0..n {
                if lo[i] > f64::MIN || hi[i] < f64::MAX {
                    let vh = OVER * y[i] + (1.0 - OVER) * z3[i];
                    z3[i] = (vh + u3[i]).clamp(lo[i], hi[i]);
                    u3[i] += vh - z3[i];
                    miss = miss.max((lo[i] - y[i]) / 0.5).max((y[i] - hi[i]) / 0.5);
                }
            }
            if it > 20 && miss < 0.03 {
                break;
            }
        }
    }
    let out: Vec<f32> = y.iter().map(|v| (v + mean) as f32).collect();
    let steep = out.windows(2).map(|w| (w[1] - w[0]).abs() / ds as f32).fold(0.0, f32::max);
    (out, steep)
}

/// Banking at each point: cross slope (rise over run), positive with the right-hand edge low (a bend to the right),
/// 0 where the road keeps its crown. Runs in and out gradually.
pub fn banking(p: &[Vec2], ds: f32, k: &Kind, flat_ends: [bool; 2]) -> Vec<f32> {
    let kap = curvature(p);
    let n = p.len();
    let most = if k.lanes == 0 { 0.03 } else if k.speed_kmh >= 60.0 { 0.075 } else { 0.065 };
    let v = k.speed_kmh.max(10.0);
    let mut e: Vec<f32> = kap
        .iter()
        .map(|c| {
            // tight bends are taken more slowly, but banked no less
            let need = v * v * c.abs() / 127.0;
            let e = (need * 0.55).min(most);
            if e < 0.018 { 0.0 } else { e * c.signum() }
        })
        .collect();
    // two running means: the bank rolls on over the length a car takes in about two seconds
    let r = ((v / 3.6 * 1.1 / ds).round() as usize).clamp(2, 40);
    for _ in 0..2 {
        let mut acc = vec![0.0f32; n + 1];
        for i in 0..n {
            acc[i + 1] = acc[i] + e[i];
        }
        e = (0..n)
            .map(|i| {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
                (acc[b] - acc[a]) / (b - a) as f32
            })
            .collect();
    }
    for (rev, flat) in flat_ends.iter().enumerate() {
        if *flat {
            for i in 0..n {
                let s = if rev == 0 { i } else { n - 1 - i } as f32 * ds;
                let t = ((s - 8.0) / 30.0).clamp(0.0, 1.0);
                e[i] *= t * t * (3.0 - 2.0 * t);
            }
        }
    }
    e
}
