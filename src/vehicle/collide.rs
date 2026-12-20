//! Vehicle-to-vehicle collisions.
//!
//! Scheme (after BeamNG's node-against-triangle collision): every collision node of one car is tested
//! against the collision triangles of the other, and the other way round, every solver step (2000 Hz) while
//! the two cars' boxes overlap. A triangle is a thin shell `radius` thick on both sides; a node inside the
//! shell is pushed out on the side it came from (remembered while the contact lasts, and found for a new
//! contact from where node and triangle were one step earlier), so a node that has crossed the triangle's
//! plane is still pushed back, not through. At 2000 Hz a 100 km/h closing speed moves a node 1.4 cm a step,
//! well inside a 5 cm shell, so nothing tunnels below about 200 m/s.
//!
//! The push is a spring and damper tuned to the effective mass of the node against the triangle's three
//! nodes (so it is steady at the step rate whatever the masses), with Coulomb friction, applied as equal and
//! opposite impulses: the node gets `+J`, the triangle's nodes `-J` shared by their barycentric weights, so
//! momentum is conserved exactly. A node deep in the shell also loses its approach speed at once. The impulses
//! go into node velocities, so the beams of both cars take the load and dent as they would against a wall.
//!
//! A car at the Rigid level takes part the same way: its "nodes" are its kept shape placed by its rigid
//! transform, the velocity at a point comes from its linear and angular velocity, and impulses go into those
//! (with the rigid body's effective mass at the point), so soft-rigid and rigid-rigid contacts use one code path.
//!
//! Broad phase: car boxes (from their collision nodes) each step; mid phase: only nodes inside the overlap of
//! the two boxes are tested, against the other car's triangles binned in a small grid over that overlap.

use super::def::TriangleDef;
use super::levels::{RigidBody, Shape};
use super::sim::Sim;
use glam::{DMat3, DVec3};
use std::collections::HashMap;

/// One side of a contact pair.
pub enum Body<'a> {
    Soft(&'a mut Sim),
    /// a rigid car: `sim.x` holds its kept shape placed by the rigid transform this step
    Rigid { sim: &'a mut Sim, rb: &'a mut RigidBody, shape: &'a Shape, iinv: DMat3 },
}

impl Body<'_> {
    #[inline]
    fn x(&self) -> &[DVec3] {
        match self {
            Body::Soft(s) => &s.x,
            Body::Rigid { sim, .. } => &sim.x,
        }
    }
    #[inline]
    fn collides(&self, i: usize) -> bool {
        match self {
            Body::Soft(s) => s.collide[i],
            Body::Rigid { sim, .. } => sim.collide[i],
        }
    }
    /// Velocity of the point `sum w_k x[n_k]`.
    #[inline]
    fn vel(&self, n: &[usize; 3], w: &[f64; 3], p: DVec3) -> DVec3 {
        match self {
            Body::Soft(s) => s.v[n[0]] * w[0] + s.v[n[1]] * w[1] + s.v[n[2]] * w[2],
            Body::Rigid { rb, .. } => rb.v + rb.w.cross(p - rb.pos),
        }
    }
    /// Inverse effective mass at the point along `d`.
    #[inline]
    fn kinv(&self, n: &[usize; 3], w: &[f64; 3], p: DVec3, d: DVec3) -> f64 {
        match self {
            Body::Soft(s) => s.inv_m[n[0]] * w[0] * w[0] + s.inv_m[n[1]] * w[1] * w[1] + s.inv_m[n[2]] * w[2] * w[2],
            Body::Rigid { rb, shape, iinv, .. } => {
                let rn = (p - rb.pos).cross(d);
                1.0 / shape.mass + rn.dot(*iinv * rn)
            }
        }
    }
    #[inline]
    fn apply(&mut self, n: &[usize; 3], w: &[f64; 3], p: DVec3, j: DVec3) {
        match self {
            Body::Soft(s) => {
                for k in 0..3 {
                    if w[k] != 0.0 {
                        let im = s.inv_m[n[k]];
                        s.v[n[k]] += j * (w[k] * im);
                    }
                }
            }
            Body::Rigid { rb, shape, iinv, .. } => {
                rb.v += j / shape.mass;
                rb.w += *iinv * (p - rb.pos).cross(j);
            }
        }
    }
    /// Box round the collision nodes.
    pub fn aabb(&self) -> (DVec3, DVec3) {
        let mut lo = DVec3::splat(f64::MAX);
        let mut hi = DVec3::splat(f64::MIN);
        let x = self.x();
        for i in 0..x.len() {
            if self.collides(i) {
                lo = lo.min(x[i]);
                hi = hi.max(x[i]);
            }
        }
        (lo, hi)
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CollideCfg {
    /// half thickness of the triangle shell, m
    pub radius: f64,
    /// Coulomb friction between the cars (metal on metal about 0.3-0.6)
    pub friction: f64,
}

impl Default for CollideCfg {
    fn default() -> Self {
        CollideCfg { radius: 0.05, friction: 0.5 }
    }
}

/// What a pair of cars remembers between steps and frames.
#[derive(Default)]
pub struct PairState {
    /// side (+1 / -1) of each live contact: key = direction bit | node << 1 | triangle << 32
    cache: HashMap<u64, i8>,
    next: HashMap<u64, i8>,
    /// summed impulse magnitude this frame, N s, and contacts seen this frame (node-triangle per step)
    pub frame_impulse: f64,
    pub frame_contacts: usize,
    /// where they touch (mean contact point this frame)
    pub point: DVec3,
    /// impulse since the contact began, N s
    pub episode_impulse: f64,
    /// time of the last step with a contact
    pub last_contact: f64,
    pub touching: bool,
    // scratch for the grid
    cells: Vec<u32>,
    starts: Vec<u32>,
    tris: Vec<u32>,
}

impl PairState {
    pub fn begin_frame(&mut self) {
        self.frame_impulse = 0.0;
        self.frame_contacts = 0;
        self.point = DVec3::ZERO;
    }
}

/// Closest point on triangle abc to p: (point, barycentric weights, inside the face region).
#[inline]
fn closest(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> (DVec3, [f64; 3], bool) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0], false);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0], false);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0], false);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0], false);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w], false);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w], false);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w], true)
}

/// One solver step of contact between two cars. Returns the number of node-triangle contacts.
pub fn step_pair(a: &mut Body, ta: &[TriangleDef], b: &mut Body, tb: &[TriangleDef], st: &mut PairState, h: f64, cfg: &CollideCfg, now: f64) -> usize {
    let r = cfg.radius.max(0.005);
    let (alo, ahi) = a.aabb();
    let (blo, bhi) = b.aabb();
    let lo = alo.max(blo) - DVec3::splat(r);
    let hi = ahi.min(bhi) + DVec3::splat(r);
    st.next.clear();
    let mut n = 0;
    if lo.x < hi.x && lo.y < hi.y && lo.z < hi.z {
        n += one_way(a, b, tb, 0, lo, hi, st, h, r, cfg.friction);
        n += one_way(b, a, ta, 1, lo, hi, st, h, r, cfg.friction);
    }
    std::mem::swap(&mut st.cache, &mut st.next);
    if n > 0 {
        st.last_contact = now;
    }
    st.frame_contacts += n;
    n
}

/// Nodes of `p` against triangles of `q` inside the region.
#[allow(clippy::too_many_arguments)]
fn one_way(p: &mut Body, q: &mut Body, tq: &[TriangleDef], dir: u64, lo: DVec3, hi: DVec3, st: &mut PairState, h: f64, r: f64, mu: f64) -> usize {
    // grid over the region
    let ext = hi - lo;
    let cell = (ext.max_element() / 12.0).max(0.12);
    let dims = ((ext / cell).ceil().as_ivec3()).clamp(glam::IVec3::ONE, glam::IVec3::splat(16));
    let ncell = (dims.x * dims.y * dims.z) as usize;
    let cell_of = |v: DVec3| -> glam::IVec3 { ((v - lo) / cell).floor().as_ivec3().clamp(glam::IVec3::ZERO, dims - 1) };
    let qx = q.x();
    // count, then fill (counting sort)
    st.starts.clear();
    st.starts.resize(ncell + 1, 0);
    st.tris.clear();
    let mut ranges: Vec<(u32, glam::IVec3, glam::IVec3)> = vec![];
    for (ti, t) in tq.iter().enumerate() {
        if !t.collision {
            continue;
        }
        let (pa, pb, pc) = (qx[t.n[0]], qx[t.n[1]], qx[t.n[2]]);
        let tlo = pa.min(pb).min(pc) - DVec3::splat(r);
        let thi = pa.max(pb).max(pc) + DVec3::splat(r);
        if tlo.x > hi.x || tlo.y > hi.y || tlo.z > hi.z || thi.x < lo.x || thi.y < lo.y || thi.z < lo.z {
            continue;
        }
        let (c0, c1) = (cell_of(tlo), cell_of(thi));
        for z in c0.z..=c1.z {
            for y in c0.y..=c1.y {
                for x in c0.x..=c1.x {
                    st.starts[((z * dims.y + y) * dims.x + x) as usize + 1] += 1;
                }
            }
        }
        ranges.push((ti as u32, c0, c1));
    }
    if ranges.is_empty() {
        return 0;
    }
    for i in 0..ncell {
        st.starts[i + 1] += st.starts[i];
    }
    st.cells.clear();
    st.cells.extend_from_slice(&st.starts[..ncell]);
    st.tris.resize(st.starts[ncell] as usize, 0);
    for &(ti, c0, c1) in &ranges {
        for z in c0.z..=c1.z {
            for y in c0.y..=c1.y {
                for x in c0.x..=c1.x {
                    let c = ((z * dims.y + y) * dims.x + x) as usize;
                    st.tris[st.cells[c] as usize] = ti;
                    st.cells[c] += 1;
                }
            }
        }
    }
    let mut count = 0;
    let np = p.x().len();
    for i in 0..np {
        if !p.collides(i) {
            continue;
        }
        let x = p.x()[i];
        if x.x < lo.x || x.y < lo.y || x.z < lo.z || x.x > hi.x || x.y > hi.y || x.z > hi.z {
            continue;
        }
        let c = cell_of(x);
        let ci = ((c.z * dims.y + c.y) * dims.x + c.x) as usize;
        let (s0, s1) = (st.starts[ci] as usize, st.starts[ci + 1] as usize);
        for k in s0..s1 {
            let ti = st.tris[k] as usize;
            let t = &tq[ti];
            let qx = q.x();
            let (ta, tb, tc) = (qx[t.n[0]], qx[t.n[1]], qx[t.n[2]]);
            let nrm = (tb - ta).cross(tc - ta);
            let nl = nrm.length();
            if nl < 1e-9 {
                continue;
            }
            let nrm = nrm / nl;
            let (cp, w, inside) = closest(x, ta, tb, tc);
            let d_plane = (x - ta).dot(nrm);
            if d_plane.abs() > 2.0 * r || (cp - x).length_squared() > 4.0 * r * r {
                continue;
            }
            let key = dir | ((i as u64) << 1) | ((ti as u64) << 32);
            let pidx = [i, i, i];
            let pw = [1.0, 0.0, 0.0];
            let vp = p.vel(&pidx, &pw, x);
            let vq = q.vel(&t.n, &w, cp);
            let vrel = vp - vq;
            let side = match st.cache.get(&key) {
                Some(&s) => s as f64,
                None => {
                    // where they were a step ago
                    let prev = d_plane - vrel.dot(nrm) * h;
                    let s = if prev.abs() > 1e-6 { prev.signum() } else { d_plane.signum() };
                    if s == 0.0 { 1.0 } else { s }
                }
            };
            let (n, depth) = if inside {
                let sd = side * d_plane;
                if sd >= r || sd <= -r {
                    continue;
                }
                (nrm * side, r - sd)
            } else {
                let dv = x - cp;
                let dl = dv.length();
                if dl >= r || dl < 1e-9 {
                    continue;
                }
                let mut n = dv / dl;
                if n.dot(nrm * side) < 0.0 {
                    n = -n;
                }
                (n, r - dl)
            };
            st.next.insert(key, side as i8);
            let kinv = p.kinv(&pidx, &pw, x, n) + q.kinv(&t.n, &w, cp, n);
            if kinv <= 0.0 {
                continue;
            }
            let m = 1.0 / kinv;
            let w0 = 0.3 / h;
            let vn = vrel.dot(n);
            // spring (up to the shell's half thickness) and a critically damped damper
            let fnorm = (m * w0 * w0 * depth.min(r) - 2.0 * m * w0 * vn).max(0.0);
            let mut jn = fnorm * h;
            // past the middle of the shell: no further in, at once
            if depth > r && vn < 0.0 {
                jn += -vn * m;
            }
            let vt = vrel - n * vn;
            let want = -vt * (m * 0.5);
            let cap = mu * jn;
            let wl = want.length();
            let jt = if wl <= cap || wl < 1e-12 { want } else { want * (cap / wl) };
            let j = n * jn + jt;
            p.apply(&pidx, &pw, x, j);
            q.apply(&t.n, &w, cp, -j);
            let jl = j.length();
            st.frame_impulse += jl;
            st.episode_impulse += jl;
            st.point += (x - st.point) / (st.frame_contacts + count + 1) as f64;
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_point_regions() {
        let (a, b, c) = (DVec3::ZERO, DVec3::X, DVec3::Y);
        let (p, w, inside) = closest(DVec3::new(0.2, 0.2, 0.5), a, b, c);
        assert!(inside && (p - DVec3::new(0.2, 0.2, 0.0)).length() < 1e-12);
        assert!(((w[0] * a + w[1] * b + w[2] * c) - p).length() < 1e-12);
        let (p, _, inside) = closest(DVec3::new(2.0, -1.0, 0.0), a, b, c);
        assert!(!inside && (p - b).length() < 1e-12);
        let (p, w, inside) = closest(DVec3::new(0.5, -1.0, 0.3), a, b, c);
        assert!(!inside && (p - DVec3::new(0.5, 0.0, 0.0)).length() < 1e-12 && (w[0] - 0.5).abs() < 1e-12);
    }
}
