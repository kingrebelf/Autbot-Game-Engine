//! Common centrelines for the drawn streets and the lane network.
use super::{geom, roads::{Road, SAMPLE_M}, settlement::Site, terrain::Ground};
use glam::Vec2;

const REACH_M: f32 = 15.0;
pub(crate) const RETURN_RADIUS: f32 = 3.5;

pub(super) fn bounds(line: &[Vec2]) -> (Vec2, Vec2) {
    line.iter().fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(lo, hi), &p| (lo.min(p), hi.max(p)))
}

pub(super) fn separated(r: &Road, s: f32) -> bool {
    r.structures.iter().any(|st| matches!(st.kind.as_str(), "bridge" | "tunnel") && s >= st.from_m - 2.0 && s <= st.to_m + 2.0)
}

/// Follow the final tangent to the first street ahead. Projecting onto the nearest
/// street instead would put a sharp dogleg at every oblique approach.
pub(super) fn reach_roads(roads: &mut [Road], buildings: &[Site], ground: &dyn Ground) {
    let lines: Vec<_> = roads.iter().map(Road::xz).collect();
    let boxes: Vec<_> = lines.iter().map(|line| bounds(line)).collect();
    let mut extensions = vec![];
    for (k, line) in lines.iter().enumerate() {
        if line.len() < 2 || geom::poly_len(line) < 2.0 {
            continue;
        }
        let r = &roads[k];
        for end in [false, true] {
            let i = if end { line.len() - 1 } else { 0 };
            if separated(r, if end { r.length_m } else { 0.0 }) {
                continue;
            }
            let p = line[i];
            let dir = (p - line[if end { i - 1 } else { 1 }]).normalize_or_zero();
            let mut best = f32::INFINITY;
            let mut target = None;
            for (j, other) in lines.iter().enumerate() {
                if j == k || other.len() < 2 {
                    continue;
                }
                let limit = REACH_M + roads[j].width_m * 0.5;
                if p.distance_squared(p.clamp(boxes[j].0, boxes[j].1)) > limit * limit {
                    continue;
                }
                let (dist, s) = geom::dist_point_poly(p, other);
                if dist > limit || separated(&roads[j], s) {
                    continue;
                }
                if dist < 0.05 {
                    target = None;
                    break;
                }
                let mut at = 0.0;
                for (m, w) in other.windows(2).enumerate() {
                    let len = w[0].distance(w[1]);
                    if let Some((q, t, u)) = geom::seg_intersect(p, p + dir * limit, w[0], w[1]) {
                        let y0 = roads[j].points[m][1];
                        let y = y0 + (roads[j].points[m + 1][1] - y0) * u;
                        let d = t * limit;
                        // (an end that lies in the other's lanes has to meet them, whatever the earthwork)
                        let rise = if d < roads[j].width_m * 0.5 { 9.0 } else { 3.5 };
                        if d < best && (y - r.points[i][1]).abs() <= rise && !separated(&roads[j], at + u * len) {
                            best = d;
                            target = Some([q.x, y, q.y]);
                        }
                    }
                    at += len;
                }
            }
            let Some(q) = target else { continue };
            if buildings.iter().any(|b| b.obb.hits_segment(p, Vec2::new(q[0], q[2]), r.width_m * 0.5)) {
                continue;
            }
            extensions.push((k, end, p, q));
        }
    }
    // Decide all contacts on the original lines. Sample the new stretches
    // before grading so all four station arrays stay in lockstep.
    for (k, end, p, q) in extensions {
        let road = &mut roads[k];
        let dest = Vec2::new(q[0], q[2]);
        let extra = p.distance(dest);
        let count = (extra / SAMPLE_M).ceil() as usize;
        let y = if end { road.points.last().unwrap()[1] } else { road.points[0][1] };
        for i in 1..=count {
            let t = i as f32 / count as f32;
            let v = p.lerp(dest, t);
            let (h, w) = ground.height_water(v.x, v.y);
            let index = if end { road.points.len() } else { 0 };
            road.points.insert(index, [v.x, y + (q[1] - y) * t, v.y]);
            road.ground.insert(index, h);
            road.water.insert(index, w);
            road.junction.insert(index, false);
        }
        road.length_m += extra;
        if !end {
            for st in &mut road.structures {
                st.from_m += extra;
                st.to_m += extra;
            }
            for bend in &mut road.bends {
                bend.at_m += extra;
            }
        }
    }
}

/// Opening on one edge of a road. Each arm draws half of each circular return,
/// from the straight kerb to the angle bisector. Both arms use the same radius.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Mouth {
    pub side: f32,
    pub lo: f32,
    pub hi: f32,
    cos: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Edge {
    pub open: bool,
    pub along: f32,
    pub out: f32,
    pub turn: f32,
    pub radius: f32,
}

impl Mouth {
    /// Intersect the two kerb lines, not just the centrelines. On a skew
    /// approach the opening is both wider and displaced along the host.
    pub fn new(s: f32, tangent: Vec2, inner: f32, arm: Vec2, half: f32) -> Option<Self> {
        let sin = tangent.perp_dot(arm);
        if sin.abs() < 0.01 {
            return None;
        }
        let cos = tangent.dot(arm).clamp(-1.0, 1.0);
        let lo = s + (cos * inner - half) / sin.abs();
        let hi = s + (cos * inner + half) / sin.abs();
        Some(Self { side: sin.signum(), lo, hi, cos })
    }

    /// The same mouth measured from another point of the road.
    pub fn moved(&self, by: f32) -> Self {
        Self { lo: self.lo + by, hi: self.hi + by, ..*self }
    }

    /// The same mouth on a road that runs the other way, whose length at the old zero is `zero`.
    pub fn turned(&self, zero: f32) -> Self {
        Self { side: -self.side, lo: zero - self.hi, hi: zero - self.lo, cos: -self.cos }
    }

    // Half turn angle, radius and distance to tangency.
    fn corner(&self, sign: f32) -> (f32, f32, f32) {
        let angle = (-sign * self.cos).acos() * 0.5;
        let radius = RETURN_RADIUS.min(10.0 / angle.tan());
        (angle, radius, radius * angle.tan())
    }

    pub fn extent(&self) -> (f32, f32) {
        (self.lo - self.corner(-1.0).2, self.hi + self.corner(1.0).2)
    }

    pub fn samples(&self, rows: &mut Vec<f32>) {
        rows.push((self.lo + self.hi) * 0.5);
        for (s, sign) in [(self.lo, -1.0), (self.hi, 1.0)] {
            let (_, _, run) = self.corner(sign);
            for i in 0..=4 {
                rows.push(s + sign * run * i as f32 / 4.0);
            }
        }
    }

    pub fn edge(&self, s: f32) -> Option<Edge> {
        let (sign, d) = if s <= self.lo + 0.001 {
            (-1.0, self.lo - s)
        } else if s >= self.hi - 0.001 {
            (1.0, s - self.hi)
        } else {
            return Some(Edge { open: true, ..Edge::default() });
        };
        let (angle, radius, run) = self.corner(sign);
        if d >= run || run < 0.001 {
            return None;
        }
        let turn = angle * (1.0 - d.max(0.0) / run);
        Some(Edge {
            open: false,
            along: sign * (run - radius * turn.sin() - d),
            out: radius * (1.0 - turn.cos()),
            turn: sign * turn,
            radius,
        })
    }
}
