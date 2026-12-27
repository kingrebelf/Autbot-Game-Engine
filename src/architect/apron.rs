//! The paving round a big building, from its walls to the pavements of its streets, as one sheet.
//!
//! It was laid in pieces (one before each side, a fan round each corner), each with joints and a slope of its own: where
//! they lapped, a corner looked like cracked ice. Now the whole ground is one grid of points in the frame of the plot. Its
//! edge is drawn on to the slabs, the heights between slabs and walls are relaxed into one even surface that clears the
//! ground, and the joints run through it from side to side.

use super::geom::Obb;
use glam::Vec2;
use std::collections::HashMap;

/// What a point at the edge of the sheet keeps to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Edge {
    /// this height
    At(f32),
    /// near this height, evened out along the edge
    Near(f32),
    Free,
}

/// The ground to be paved, in the frame of the plot.
pub(super) trait Ground {
    fn inside(&self, l: Vec2) -> bool;
    /// the least height of the paving
    fn floor(&self, l: Vec2) -> f32;
    fn edge(&self, l: Vec2) -> Edge;
}

pub(super) struct Apron {
    lot: Obb,
    xs: Vec<f32>,
    zs: Vec<f32>,
    /// the points, row by row along x, in the frame of the plot
    pub p: Vec<Vec2>,
    pub y: Vec<f32>,
    /// the squares that are paved
    cells: Vec<bool>,
}

/// Lines through all of `breaks`, none further than `step` apart.
fn lines(mut breaks: Vec<f32>, step: f32) -> Vec<f32> {
    breaks.sort_by(f32::total_cmp);
    breaks.dedup_by(|a, b| *a - *b < 0.02);
    let mut v = vec![];
    for w in breaks.windows(2) {
        let n = ((w[1] - w[0]) / step).ceil().max(1.0) as usize;
        v.extend((0..n).map(|i| w[0] + (w[1] - w[0]) * i as f32 / n as f32));
    }
    v.extend(breaks.last());
    v
}

impl Apron {
    pub const STEP: f32 = 1.25;

    /// `xs` and `zs`: lines the grid has to have (the walls, the edges of the plot, the ends).
    pub fn new(lot: Obb, xs: Vec<f32>, zs: Vec<f32>, g: &dyn Ground) -> Option<Apron> {
        let (xs, zs) = (lines(xs, Self::STEP), lines(zs, Self::STEP));
        let (nx, nz) = (xs.len(), zs.len());
        if nx < 2 || nz < 2 {
            return None;
        }
        let at = |i: usize, j: usize| Vec2::new(xs[i], zs[j]);
        let inside: Vec<bool> = (0..nx * nz).map(|k| g.inside(at(k % nx, k / nx))).collect();
        let around = |i: usize, j: usize| {
            (j.saturating_sub(1)..(j + 2).min(nz)).flat_map(move |b| (i.saturating_sub(1)..(i + 2).min(nx)).map(move |a| (a, b)))
        };
        // points just outside are drawn on to the edge
        let mut there = inside.clone();
        let mut p: Vec<Vec2> = (0..nx * nz).map(|k| at(k % nx, k / nx)).collect();
        for k in (0..nx * nz).filter(|k| !inside[*k]) {
            let from = p[k];
            let best = around(k % nx, k / nx)
                .filter(|(a, b)| inside[b * nx + a])
                .map(|(a, b)| {
                    let (mut lo, mut hi) = (at(a, b), from);
                    for _ in 0..8 {
                        let m = (lo + hi) * 0.5;
                        if g.inside(m) { lo = m } else { hi = m }
                    }
                    lo
                })
                .min_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
            if let Some(q) = best {
                (p[k], there[k]) = (q, true);
            }
        }
        let cells: Vec<bool> = (0..(nx - 1) * (nz - 1))
            .map(|c| {
                let k = c / (nx - 1) * nx + c % (nx - 1);
                let q = [k, k + 1, k + nx + 1, k + nx];
                q.iter().all(|k| there[*k]) && q.iter().any(|k| inside[*k]) && g.inside(q.iter().map(|k| p[*k]).sum::<Vec2>() * 0.25)
            })
            .collect();
        if !cells.contains(&true) {
            return None;
        }
        let mut s = Apron { lot, xs, zs, p, y: vec![0.0; nx * nz], cells };
        s.relax(g);
        Some(s)
    }

    fn nx(&self) -> usize {
        self.xs.len()
    }

    fn cell(&self, i: isize, j: isize) -> bool {
        let (w, h) = (self.nx() as isize - 1, self.zs.len() as isize - 1);
        (0..w).contains(&i) && (0..h).contains(&j) && self.cells[(j * w + i) as usize]
    }

    /// The heights: an even surface between the edges, over the ground.
    fn relax(&mut self, g: &dyn Ground) {
        let nx = self.nx();
        // each point's neighbours along the edges of paved squares, the nearer the stronger
        let mut points: Vec<(usize, Vec<(usize, f32)>, f32, Edge)> = vec![];
        for k in 0..self.p.len() {
            let (i, j) = ((k % nx) as isize, (k / nx) as isize);
            let c = [self.cell(i - 1, j - 1), self.cell(i, j - 1), self.cell(i, j), self.cell(i - 1, j)];
            if c == [false; 4] {
                continue;
            }
            let mut near = vec![];
            for (sides, there, n) in [([c[0], c[1]], j > 0, k.wrapping_sub(nx)), ([c[1], c[2]], true, k + 1), ([c[2], c[3]], true, k + nx), ([c[3], c[0]], i > 0, k.wrapping_sub(1))] {
                let share = sides.iter().filter(|c| **c).count() as f32 * 0.5;
                if there && share > 0.0 {
                    near.push((n, share / self.p[n].distance(self.p[k]).max(0.1)));
                }
            }
            let edge = if c == [true; 4] { Edge::Free } else { g.edge(self.p[k]) };
            let floor = g.floor(self.p[k]);
            self.y[k] = if let Edge::At(y) = edge { y } else { floor };
            points.push((k, near, floor, edge));
        }
        for _ in 0..400 {
            let mut moved = 0f32;
            for (k, near, floor, edge) in &points {
                let sum: f32 = near.iter().map(|n| n.1).sum();
                let even = near.iter().map(|n| self.y[n.0] * n.1).sum::<f32>() / sum;
                let want = match edge {
                    Edge::At(_) => continue,
                    Edge::Near(y) => (even + y) * 0.5,
                    Edge::Free => even,
                };
                let y = (self.y[*k] + (want - self.y[*k]) * 1.6).max(*floor);
                moved = moved.max((y - self.y[*k]).abs());
                self.y[*k] = y;
            }
            if moved < 5e-4 {
                break;
            }
        }
    }

    /// The paved squares: row, first and last point.
    pub fn runs(&self) -> Vec<[u16; 3]> {
        let w = self.nx() - 1;
        let mut v = vec![];
        for (j, row) in self.cells.chunks(w).enumerate() {
            let mut i = 0;
            while i < w {
                let n = row[i..].iter().take_while(|c| **c).count();
                if n > 0 {
                    v.push([j as u16, i as u16, (i + n) as u16]);
                }
                i += n + 1;
            }
        }
        v
    }

    pub fn rows(&self) -> impl Iterator<Item = &[Vec2]> {
        self.p.chunks(self.nx())
    }

    /// The lines along its edge where `on` says so of both ends: the numbers of the points, the paving to one side.
    pub fn rims(&self, on: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
        let nx = self.nx();
        let mut next: HashMap<usize, usize> = HashMap::new();
        for j in 0..self.zs.len() as isize - 1 {
            for i in 0..nx as isize - 1 {
                if !self.cell(i, j) {
                    continue;
                }
                let k = j as usize * nx + i as usize;
                for (a, b, open) in [(k, k + 1, !self.cell(i, j - 1)), (k + 1, k + nx + 1, !self.cell(i + 1, j)), (k + nx + 1, k + nx, !self.cell(i, j + 1)), (k + nx, k, !self.cell(i - 1, j))] {
                    if open && on(a) && on(b) {
                        next.insert(a, b);
                    }
                }
            }
        }
        let ends: std::collections::HashSet<usize> = next.values().copied().collect();
        let mut starts: Vec<usize> = next.keys().copied().collect();
        // (the first of each line before any other, then what is left: rings)
        starts.sort_by_key(|k| (ends.contains(k), *k));
        let mut out = vec![];
        for s in starts {
            let mut line = vec![s];
            while let Some(n) = next.remove(line.last().unwrap()) {
                line.push(n);
            }
            if line.len() > 1 {
                out.push(line);
            }
        }
        out
    }

    /// The height of the paving at a place in the world.
    pub fn at(&self, p: Vec2) -> Option<f32> {
        let l = self.lot.to_local(p);
        let of = |v: &[f32], x: f32| {
            let i = v.partition_point(|a| *a <= x);
            (i > 0 && i < v.len()).then(|| (i - 1, (x - v[i - 1]) / (v[i] - v[i - 1])))
        };
        let ((i, u), (j, v)) = (of(&self.xs, l.x)?, of(&self.zs, l.y)?);
        self.cell(i as isize, j as isize).then(|| {
            let k = j * self.nx() + i;
            let [a, b, c, d] = [k, k + 1, k + self.nx() + 1, k + self.nx()].map(|k| self.y[k]);
            (a + (b - a) * u) * (1.0 - v) + (d + (c - d) * u) * v
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A house of 10 by 10 m on hollow ground; the slabs run round the corner beyond it, 60 cm higher.
    struct Corner;
    impl Ground for Corner {
        fn inside(&self, l: Vec2) -> bool {
            let round = if l.x > 6.0 && l.y > 6.0 { l.distance(Vec2::splat(6.0)) < 6.0 } else { l.max_element() < 12.0 };
            round && l.min_element() > -5.0 && l.abs().max_element() >= 5.0
        }
        fn floor(&self, l: Vec2) -> f32 {
            0.04 - 0.3 * (l.x * 1.3).sin().abs()
        }
        fn edge(&self, l: Vec2) -> Edge {
            if l.max_element() > 7.0 && !self.inside(l + l.max(Vec2::ZERO).normalize_or_zero() * 0.1) {
                Edge::At(0.6)
            } else if l.min_element() < -4.9 && l.max_element() > 5.1 {
                Edge::Free
            } else {
                Edge::Near(self.floor(l))
            }
        }
    }

    #[test]
    fn a_corner_is_one_even_sheet() {
        let lot = Obb { c: Vec2::new(30.0, 40.0), half: Vec2::splat(6.0), angle: 0.3 };
        let a = Apron::new(lot, vec![-5.0, 5.0, 14.0], vec![-5.0, 5.0, 14.0], &Corner).unwrap();
        // paved everywhere but in the house, up to the round edge of the slabs
        for (p, paved) in [((0.0, 0.0), false), ((8.0, 0.0), true), ((9.5, 9.5), true), ((11.0, 11.0), false), ((0.0, 11.5), true)] {
            assert_eq!(a.at(lot.to_world(p.into())).is_some(), paved, "{p:?}");
        }
        let nx = a.nx();
        let mut area = 0.0;
        for [j, i0, i1] in a.runs() {
            for i in i0..i1 {
                let k = j as usize * nx + i as usize;
                let q = [k, k + 1, k + nx + 1, k + nx];
                area += (a.p[q[2]] - a.p[q[0]]).perp_dot(a.p[q[3]] - a.p[q[1]]) * 0.5;
                // no square falls more than the slope needs, and none lies under the ground
                for (m, n) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                    let (m, n) = (q[m], q[n]);
                    assert!((a.y[m] - a.y[n]).abs() <= 0.02 + 0.22 * a.p[m].distance(a.p[n]).max(0.3), "{:?} {} {:?} {}", a.p[m], a.y[m], a.p[n], a.y[n]);
                }
                assert!(q.iter().all(|k| a.y[*k] >= Corner.floor(a.p[*k]) - 1e-3));
            }
        }
        let whole = 17.0 * 17.0 - 100.0 - 36.0 * (1.0 - std::f32::consts::FRAC_PI_4);
        assert!((area - whole).abs() < 1.5, "{area} of {whole}");
        // one line along the slabs, from end to end
        let rims = a.rims(|k| a.y[k] == 0.6);
        assert_eq!(rims.len(), 1);
        assert!(rims[0].len() > 20);
    }
}
