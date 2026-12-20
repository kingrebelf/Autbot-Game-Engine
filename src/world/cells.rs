//! Cell keys: the surface of every body cut into cells about `cell_size` metres across, so the world can be
//! kept, loaded and saved a piece at a time.
//!
//! The grid is a cube-sphere like the terrain's (terrain.rs): each of the six cube faces is an `n` x `n` grid,
//! with `n` worked out from the body's radius so a cell is about `cell_size` wide whatever the planet. The cube
//! is mapped with equal angles (u = tan(a * pi / 4)) rather than straight off the cube, so cells near the face
//! edges are not stretched: the biggest is about 1.4 times the area of the smallest, where the plain cube map
//! gives 5 times. Everything here is pure maths on unit directions in the body frame, so it is cheap and tested
//! without an engine.
//!
//! `layer` 0 is the surface. Interiors (phase 4) get their own layers and key space, which is why it is there.

use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::f64::consts::FRAC_PI_4;

/// One cell of one body. Ordered and hashable so it can key maps and sort deterministically.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellKey {
    /// Index of the body in the cosmos (saves write its name instead, see world/mod.rs).
    pub body: u16,
    /// 0 = the surface; interiors use their own layers later.
    pub layer: u8,
    /// Cube face 0-5: +X, -X, +Y, -Y, +Z, -Z.
    pub face: u8,
    pub i: u32,
    pub j: u32,
}

impl std::fmt::Display for CellKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}:{}:{}:{}", self.body, self.layer, self.face, self.i, self.j)
    }
}

/// (normal, u axis, v axis) of each cube face. Any right-handed or left-handed choice works as long as
/// `key_of` and `dir_of` use the same one.
const FACES: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
    ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
];

fn axes(face: u8) -> (DVec3, DVec3, DVec3) {
    let (n, u, v) = FACES[face as usize % 6];
    (DVec3::from(n), DVec3::from(u), DVec3::from(v))
}

/// The cell grid of one body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellGrid {
    pub body: u16,
    /// Datum radius in metres.
    pub radius: f64,
    /// Cells along one edge of a cube face.
    pub n: u32,
}

impl CellGrid {
    /// A grid whose cells are about `cell_size` metres across at the middle of each face.
    pub fn new(body: u16, radius: f64, cell_size: f64) -> CellGrid {
        let quarter = std::f64::consts::FRAC_PI_2 * radius.max(1.0);
        let n = (quarter / cell_size.max(1.0)).round().clamp(1.0, 4.0e6) as u32;
        CellGrid { body, radius: radius.max(1.0), n }
    }

    /// Width of a cell at the middle of a face, in metres.
    pub fn cell_size(&self) -> f64 {
        std::f64::consts::FRAC_PI_2 * self.radius / self.n as f64
    }

    /// The surface cell a direction from the body centre falls in (`dir` need not be normalised).
    pub fn key_of(&self, dir: DVec3) -> CellKey {
        let a = dir.abs();
        let face = if a.x >= a.y && a.x >= a.z {
            if dir.x >= 0.0 { 0 } else { 1 }
        } else if a.y >= a.z {
            if dir.y >= 0.0 { 2 } else { 3 }
        } else if dir.z >= 0.0 {
            4
        } else {
            5
        };
        let (nrm, u, v) = axes(face);
        let p = dir / dir.dot(nrm).max(1e-300);
        let cell = |t: f64| (((t.atan() / FRAC_PI_4) + 1.0) * 0.5 * self.n as f64).floor().clamp(0.0, self.n as f64 - 1.0) as u32;
        CellKey { body: self.body, layer: 0, face, i: cell(p.dot(u)), j: cell(p.dot(v)) }
    }

    /// Unit direction of a point of a face given in cell units (i, j may run past the face, which the
    /// neighbour search uses to step over an edge).
    fn dir_at(&self, face: u8, fi: f64, fj: f64) -> DVec3 {
        let (nrm, u, v) = axes(face);
        let t = |c: f64| ((c / self.n as f64 * 2.0 - 1.0) * FRAC_PI_4).tan();
        (nrm + u * t(fi) + v * t(fj)).normalize()
    }

    /// Unit direction of the centre of a cell.
    pub fn center(&self, k: CellKey) -> DVec3 {
        self.dir_at(k.face, k.i as f64 + 0.5, k.j as f64 + 0.5)
    }

    /// The four corners of a cell (unit directions).
    pub fn corners(&self, k: CellKey) -> [DVec3; 4] {
        let (i, j) = (k.i as f64, k.j as f64);
        [self.dir_at(k.face, i, j), self.dir_at(k.face, i + 1.0, j), self.dir_at(k.face, i + 1.0, j + 1.0), self.dir_at(k.face, i, j + 1.0)]
    }

    /// Distance along the surface (metres at the datum radius) from the centre of a cell to its farthest corner:
    /// every point of the cell is within this of its centre.
    pub fn bound_radius(&self, k: CellKey) -> f64 {
        let c = self.center(k);
        self.corners(k).iter().map(|p| self.arc(c, *p)).fold(0.0, f64::max)
    }

    /// Distance along the surface between two directions, in metres at the datum radius.
    pub fn arc(&self, a: DVec3, b: DVec3) -> f64 {
        let (a, b) = (a.normalize_or_zero(), b.normalize_or_zero());
        a.cross(b).length().atan2(a.dot(b)) * self.radius
    }

    /// The cells around a cell (up to 8: fewer at the corners of the cube, where three faces meet).
    /// Works across cube faces: a step past a face edge is taken on the plane of the face and mapped back onto
    /// the sphere, which lands in the right cell of the next face.
    pub fn neighbours(&self, k: CellKey) -> Vec<CellKey> {
        let mut out = Vec::with_capacity(8);
        for dj in -1i64..=1 {
            for di in -1i64..=1 {
                if di == 0 && dj == 0 {
                    continue;
                }
                let (ni, nj) = (k.i as i64 + di, k.j as i64 + dj);
                let nk = if ni >= 0 && nj >= 0 && ni < self.n as i64 && nj < self.n as i64 {
                    CellKey { i: ni as u32, j: nj as u32, ..k }
                } else {
                    let mut nk = self.key_of(self.dir_at(k.face, ni as f64 + 0.5, nj as f64 + 0.5));
                    nk.layer = k.layer;
                    nk
                };
                if nk != k && !out.contains(&nk) {
                    out.push(nk);
                }
            }
        }
        out
    }

    /// Every cell that comes within `radius` metres (along the surface) of `dir`, nearest first.
    /// A flood fill from the cell under `dir` through `neighbours`, so it crosses cube faces like any other edge.
    pub fn within(&self, dir: DVec3, radius: f64) -> Vec<(CellKey, f64)> {
        let start = self.key_of(dir);
        let mut seen: HashSet<CellKey> = HashSet::new();
        let mut queue = VecDeque::new();
        let mut out = vec![];
        seen.insert(start);
        queue.push_back(start);
        // a cell's corners are at most this far from its centre (equal-angle cells vary by under 1.5x; keep slack)
        let slack = self.cell_size() * 1.1;
        while let Some(k) = queue.pop_front() {
            let d = self.arc(dir, self.center(k));
            if k != start && d > radius + slack {
                continue;
            }
            if k == start || d <= radius + self.bound_radius(k) {
                out.push((k, d));
            } else {
                continue;
            }
            for nk in self.neighbours(k) {
                if seen.insert(nk) {
                    queue.push_back(nk);
                }
            }
            if out.len() > 200_000 {
                break;
            }
        }
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> CellGrid {
        CellGrid::new(0, 320_000.0, 256.0)
    }

    fn rnd(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        }
    }

    #[test]
    fn size_follows_radius() {
        let g = grid();
        assert_eq!(g.n, 1963);
        assert!((g.cell_size() - 256.0).abs() < 1.0);
        assert_eq!(CellGrid::new(0, 6_371_000.0, 256.0).n, 39_092);
        assert_eq!(CellGrid::new(0, 100.0, 256.0).n, 1, "a tiny body is one cell per face");
    }

    #[test]
    fn key_round_trip_and_point_inside() {
        let g = grid();
        let mut r = rnd(7);
        for _ in 0..5000 {
            let d = DVec3::new(r(), r(), r()).normalize();
            let k = g.key_of(d);
            assert!(k.i < g.n && k.j < g.n && k.face < 6);
            // the centre of the cell is in the cell, and the point is within the cell's bound of its centre
            assert_eq!(g.key_of(g.center(k)), k);
            assert!(g.arc(d, g.center(k)) <= g.bound_radius(k) + 1e-6);
            // scale does not matter
            assert_eq!(g.key_of(d * 123.0), k);
        }
    }

    #[test]
    fn faces_cover_the_sphere() {
        let g = grid();
        let axes = [DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y, DVec3::Z, -DVec3::Z];
        for (f, a) in axes.iter().enumerate() {
            let k = g.key_of(*a);
            assert_eq!(k.face as usize, f);
            // the middle of a face is the middle cell (n is odd here)
            assert_eq!((k.i, k.j), (g.n / 2, g.n / 2));
        }
    }

    #[test]
    fn cells_are_evenly_sized() {
        let g = grid();
        let size = |k: CellKey| {
            let c = g.corners(k);
            g.arc(c[0], c[1]).max(g.arc(c[1], c[2]))
        };
        let mid = size(CellKey { body: 0, layer: 0, face: 0, i: g.n / 2, j: g.n / 2 });
        let edge = size(CellKey { body: 0, layer: 0, face: 0, i: 0, j: g.n / 2 });
        let corner = size(CellKey { body: 0, layer: 0, face: 0, i: 0, j: 0 });
        assert!((mid - 256.0).abs() < 2.0, "{mid}");
        for s in [edge, corner] {
            assert!(s > 0.6 * mid && s < 1.5 * mid, "{s} vs {mid}");
        }
    }

    #[test]
    fn neighbours_inside_a_face() {
        let g = grid();
        let k = CellKey { body: 0, layer: 0, face: 2, i: 10, j: 20 };
        let n = g.neighbours(k);
        assert_eq!(n.len(), 8);
        for nk in &n {
            assert_eq!(nk.face, 2);
            assert!(nk.i.abs_diff(10) <= 1 && nk.j.abs_diff(20) <= 1);
            // symmetric
            assert!(g.neighbours(*nk).contains(&k));
        }
    }

    #[test]
    fn neighbours_across_edges_and_corners() {
        let g = grid();
        let mut r = rnd(3);
        let last = g.n - 1;
        for face in 0..6u8 {
            for (i, j) in [(0, 500), (last, 700), (900, 0), (1200, last), (0, 0), (last, last), (0, last), (last, 0)] {
                let k = CellKey { body: 0, layer: 0, face, i, j };
                let n = g.neighbours(k);
                let corner = (i == 0 || i == last) && (j == 0 || j == last);
                assert_eq!(n.len(), if corner { 7 } else { 8 }, "{k} {n:?}");
                assert!(n.iter().any(|nk| nk.face != face), "{k} has a neighbour on another face");
                for nk in &n {
                    // a neighbour is next door: its centre is about one or 1.4 cells away
                    let d = g.arc(g.center(k), g.center(*nk));
                    assert!(d > 100.0 && d < 2.2 * 256.0, "{k} -> {nk}: {d}");
                    assert!(g.neighbours(*nk).contains(&k), "{k} -> {nk} is not symmetric");
                }
            }
        }
        // random cells: neighbours are close and distinct
        for _ in 0..300 {
            let k = g.key_of(DVec3::new(r(), r(), r()));
            let n = g.neighbours(k);
            assert!(n.len() >= 7);
        }
    }

    #[test]
    fn within_radius_matches_brute_force_and_crosses_faces() {
        let g = CellGrid::new(0, 20_000.0, 256.0); // small planet: fewer cells to brute-force
        let r = 1500.0;
        // on a cube corner (three faces), on an edge and in the middle of a face
        for dir in [DVec3::ONE.normalize(), DVec3::new(1.0, 1.0, 0.3).normalize(), DVec3::new(0.1, 1.0, 0.05).normalize()] {
            let got: HashSet<CellKey> = g.within(dir, r).into_iter().map(|(k, _)| k).collect();
            let mut want = HashSet::new();
            for face in 0..6u8 {
                for i in 0..g.n {
                    for j in 0..g.n {
                        let k = CellKey { body: 0, layer: 0, face, i, j };
                        let c = g.center(k);
                        if g.arc(dir, c) <= r - g.bound_radius(k) {
                            want.insert(k); // wholly inside: must be found
                        }
                    }
                }
            }
            assert!(want.is_subset(&got), "missing {:?}", want.difference(&got).collect::<Vec<_>>());
            for k in &got {
                assert!(g.arc(dir, g.center(*k)) <= r + g.bound_radius(*k) + 1e-6, "{k} too far");
            }
            assert!(got.iter().map(|k| k.face).collect::<HashSet<_>>().len() >= if dir.x > 0.5 { 2 } else { 1 });
            // about pi r^2 / cell area cells
            let expect = std::f64::consts::PI * r * r / (g.cell_size() * g.cell_size());
            assert!((got.len() as f64) > expect * 0.8 && (got.len() as f64) < expect * 2.0, "{} vs {expect}", got.len());
        }
        // nearest first
        let w = g.within(DVec3::Y, 1000.0);
        assert_eq!(w[0].0, g.key_of(DVec3::Y));
        assert!(w.windows(2).all(|p| p[0].1 <= p[1].1));
    }
}
