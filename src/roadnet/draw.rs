//! Road markings as geometry (lane lines, centre and edge lines, stop and give-way lines, zebra and
//! signalised crossings, parking bay lines, lane arrows) and where signal heads stand.
//!
//! Markings are flat triangles a few centimetres above the road, drawn with the entity shader's road-paint
//! material (`M_MARK`), which is a decal like the road surface so it wins the depth test the same way.

use super::geom::{self, right, xz};
use super::*;
use crate::treegen::Mesh;

/// Material id of road paint in the entity shader (shaders/entity.wgsl `M_MARK`).
pub const M_MARK: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paint {
    White,
    Yellow,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Markings {
    pub tris: Vec<[Vec3; 3]>,
    pub paint: Vec<Paint>,
}

impl Markings {
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, p: Paint) {
        self.tris.push([a, b, c]);
        self.tris.push([a, c, d]);
        self.paint.push(p);
        self.paint.push(p);
    }
    /// A strip of paint from a to b, `w` wide.
    fn strip(&mut self, a: Vec3, b: Vec3, w: f32, p: Paint) {
        let d = xz(b - a);
        if d.length() < 0.02 {
            return;
        }
        let r = right(d.normalize()) * (w * 0.5);
        let r3 = Vec3::new(r.x, 0.0, r.y);
        self.quad(a - r3, a + r3, b + r3, b - r3, p);
    }
    /// A line along a polyline, solid or dashed (on, off metres), over distances [s0, s1].
    fn line(&mut self, pts: &[Vec3], w: f32, dash: Option<(f32, f32)>, s0: f32, s1: f32, p: Paint) {
        if pts.len() < 2 || s1 <= s0 {
            return;
        }
        match dash {
            None => {
                let seg = geom::slice(pts, s0, s1);
                for q in seg.windows(2) {
                    self.strip(q[0], q[1], w, p);
                }
            }
            Some((on, off)) => {
                let mut s = s0;
                while s < s1 {
                    let e = (s + on).min(s1);
                    let seg = geom::slice(pts, s, e);
                    for q in seg.windows(2) {
                        self.strip(q[0], q[1], w, p);
                    }
                    s += on + off;
                }
            }
        }
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, p: Paint) {
        self.tris.push([a, b, c]);
        self.paint.push(p);
    }
    pub fn lift(&mut self, f: &dyn Fn(Vec3) -> Vec3) {
        for t in self.tris.iter_mut() {
            for v in t.iter_mut() {
                *v = f(*v);
            }
        }
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
}

fn v3(d: Vec2) -> Vec3 {
    Vec3::new(d.x, 0.0, d.y)
}

/// An arrow painted in a lane: `tip` is where it points from, `t` the lane direction, for these movements.
fn arrow(m: &mut Markings, base: Vec3, t: Vec2, moves: &[Movement], left_hand: bool) {
    let r = right(t);
    let stem_len = 3.0;
    let tip = base + v3(t) * stem_len;
    m.strip(base, tip, 0.18, Paint::White);
    let head = |m: &mut Markings, at: Vec3, dir: Vec2| {
        let s = right(dir);
        m.tri(at + v3(s) * 0.35, at - v3(s) * 0.35, at + v3(dir) * 1.0, Paint::White);
    };
    for mv in moves {
        match mv {
            Movement::Straight => head(m, tip, t),
            Movement::Left | Movement::Right => {
                let side = if *mv == Movement::Right { r } else { -r };
                let mid = base + v3(t) * (stem_len - 0.4);
                let out = mid + v3(side) * 0.6;
                m.strip(mid, out, 0.18, Paint::White);
                head(m, out, side);
            }
            Movement::UTurn => {
                let side = if left_hand { r } else { -r };
                let top = tip;
                let over = top + v3(side) * 0.9;
                m.strip(top, over, 0.18, Paint::White);
                let back = over - v3(t) * 1.2;
                m.strip(over, back, 0.18, Paint::White);
                head(m, back, -t);
            }
            _ => {}
        }
    }
}

impl RoadNetwork {
    /// Markings of one road: lines, stop lines and crossings at both ends, mid-block crossings, kerbside bays
    /// and lane arrows. `lines`: lane, centre and edge lines too (off where the road surface already paints its
    /// own lines, as the architect's asphalt does).
    pub fn road_markings(&self, rid: RoadId, lines: bool) -> Markings {
        let mut m = Markings::default();
        let Some(r) = self.road(rid) else { return m };
        let lh = self.config.left_hand;
        let p = &r.profile;
        let paved = matches!(r.surface.as_str(), "asphalt" | "concrete" | "permeable" | "composite");
        if !self.config.markings || !r.since(PAINT_FROM) || !paved || !p.vehicles || !p.marked {
            return m;
        }
        let len = r.length;
        let c = geom::slice(&r.centre, r.trim[0], len - r.trim[1]);
        let run = geom::length(&c);
        if lines && run > 1.0 {
            let mut lanes: Vec<&Lane> = r.lanes.iter().collect();
            lanes.sort_by(|a, b| a.offset.total_cmp(&b.offset));
            for w in lanes.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a.dir == b.dir {
                    let o = (a.offset + b.offset) * 0.5;
                    let pts = geom::offset(&c, o);
                    m.line(&pts, 0.12, Some((3.0, 9.0)), 0.0, (run - 25.0).max(0.0), Paint::White);
                    m.line(&pts, 0.12, None, (run - 25.0).max(0.0), run, Paint::White);
                } else if p.divided() {
                    for (l, sgn) in [(a, 1.0), (b, -1.0)] {
                        let o = l.offset + sgn * (l.width * 0.5 - 0.2);
                        m.line(&geom::offset(&c, o), 0.15, None, 0.0, run, if self.config.yellow_centre { Paint::Yellow } else { Paint::White });
                    }
                } else {
                    let o = (a.offset + b.offset) * 0.5;
                    let col = if self.config.yellow_centre { Paint::Yellow } else { Paint::White };
                    if a.overtaking && !self.config.yellow_centre {
                        m.line(&geom::offset(&c, o), 0.12, Some((4.0, 8.0)), 0.0, run, col);
                    } else {
                        m.line(&geom::offset(&c, o - 0.12), 0.1, None, 0.0, run, col);
                        m.line(&geom::offset(&c, o + 0.12), 0.1, None, 0.0, run, col);
                    }
                }
            }
            if p.rank >= 3 {
                let (el, er) = p.lane_edges(lh);
                m.line(&geom::offset(&c, el + 0.1), 0.15, None, 0.0, run, Paint::White);
                m.line(&geom::offset(&c, er - 0.1), 0.15, None, 0.0, run, Paint::White);
            }
        }
        // stop and give-way lines, arrows
        for l in &r.lanes {
            if let Some(st) = &l.stop_line {
                let back = 0.3;
                let (q, t) = geom::at(&l.points, (st.s - back).max(0.0));
                let rt = v3(right(t)) * (l.width * 0.5 - 0.05);
                match st.control {
                    Control::Stop | Control::AllWayStop | Control::Signal => {
                        let a = q - rt;
                        let b = q + rt;
                        let tt = v3(t) * 0.2;
                        m.quad(a - tt, b - tt, b + tt, a + tt, Paint::White);
                    }
                    _ => {
                        // a dashed give-way line
                        let n = ((l.width / 0.9).floor() as usize).max(1);
                        for k in 0..n {
                            let f0 = k as f32 / n as f32;
                            let f1 = f0 + 0.5 / n as f32;
                            let a = (q - rt).lerp(q + rt, f0);
                            let b = (q - rt).lerp(q + rt, f1);
                            let tt = v3(t) * 0.15;
                            m.quad(a - tt, b - tt, b + tt, a + tt, Paint::White);
                        }
                    }
                }
            }
            // arrows where a lane has a choice or a stop line
            if l.length > 22.0 && (l.successors.len() > 1 || l.stop_line.is_some()) {
                let mut moves: Vec<Movement> = l.successors.iter().filter_map(|c| self.connector(*c)).map(|c| c.movement).collect();
                moves.sort_by_key(|m| *m as u8);
                moves.dedup();
                if !moves.is_empty() && moves.iter().all(|m| !matches!(m, Movement::Merge | Movement::Diverge)) {
                    let (q, t) = geom::at(&l.points, l.length - 14.0);
                    arrow(&mut m, q, t, &moves, lh);
                }
            }
        }
        // crossings: at both ends and mid-block
        let mut xs: Vec<&Crossing> = r.crossings.iter().collect();
        for j in [r.a, r.b] {
            if let Some(jn) = self.junction(j) {
                xs.extend(jn.crossings.iter().filter(|x| x.road == rid));
            }
        }
        for x in xs {
            let (a, b) = (x.points[0], x.points[1]);
            let across = xz(b - a);
            let wid = across.length();
            if wid < 0.5 {
                continue;
            }
            let u = across / wid;
            let along = v3(Vec2::new(u.y, -u.x)) * (x.width * 0.5);
            match x.kind {
                CrossingKind::Zebra => {
                    let mut o = 0.3;
                    while o + 0.5 <= wid - 0.2 {
                        let p0 = a + v3(u) * o;
                        let p1 = a + v3(u) * (o + 0.5);
                        m.quad(p0 - along, p1 - along, p1 + along, p0 + along, Paint::White);
                        o += 1.0;
                    }
                }
                CrossingKind::Signalised => {
                    for sgn in [-1.0f32, 1.0] {
                        let off = along * sgn;
                        m.strip(a + off, b + off, 0.2, Paint::White);
                    }
                }
                CrossingKind::Unmarked => {}
            }
        }
        // kerbside bays: a tick at every bay end and a line along the lane side
        for s in &r.parking {
            let t = s.heading;
            let rt = right(t);
            let half = s.length * 0.5 + 0.1;
            let hw = s.width * 0.5 + 0.1;
            // which side faces the traffic: the lane is on the side towards the centreline
            let lane_side = r.lanes.iter().find(|l| Some(l.id) == s.lane).map(|l| geom::project(&l.points, xz(s.pos)).2).map(|q| if xz(q - s.pos).dot(rt) > 0.0 { 1.0 } else { -1.0 }).unwrap_or(1.0);
            let inner = s.pos + v3(rt) * (hw * lane_side);
            let outer = s.pos - v3(rt) * (hw * lane_side);
            for e in [-half, half] {
                let d = v3(t) * e;
                m.strip(inner + d, outer.lerp(inner, 0.4) + d, 0.1, Paint::White);
            }
            m.strip(inner - v3(t) * half, inner + v3(t) * half, 0.1, Paint::White);
        }
        m
    }

    /// Bay lines of a lot.
    pub fn lot_markings(&self, id: u32) -> Markings {
        let mut m = Markings::default();
        let Some(Some(lot)) = self.lots.get(id as usize) else { return m };
        for s in &lot.spaces {
            let t = s.heading;
            let rt = v3(right(t)) * (s.width * 0.5 + 0.07);
            let half = v3(t) * (s.length * 0.5);
            for sgn in [-1.0f32, 1.0] {
                // (in pieces that follow the ground)
                for k in 0..4 {
                    let [a, b] = [k, k + 1].map(|k| s.pos + rt * sgn + half * (k as f32 * 0.5 - 1.0));
                    m.strip(a, b, 0.1, Paint::White);
                }
            }
        }
        m
    }

    /// Where signal heads stand: one per approach of each signalled junction, beside the kerb lane at the stop
    /// line, facing the traffic: (junction, leg, position on the ground, facing, connectors it shows).
    pub fn signal_heads(&self) -> Vec<(JunctionId, usize, Vec3, Vec2, Vec<u16>)> {
        let lh = self.config.left_hand;
        let mut v = vec![];
        for j in self.junctions_iter() {
            if j.signal.is_none() {
                continue;
            }
            for (k, leg) in j.legs.iter().enumerate() {
                let conns: Vec<u16> = j.connectors.iter().filter(|c| c.from.road == leg.road.0 && self.lane(c.from).map(|l| l.to_junction == j.id).unwrap_or(false)).map(|c| c.id.idx).collect();
                if conns.is_empty() {
                    continue;
                }
                let Some(r) = self.road(leg.road) else { continue };
                let (left, right_edge) = r.profile.kerbs(lh);
                let walk = r.profile.sidewalk_w;
                let setback = if walk > 0.2 { (walk * 0.4).min(0.6) } else { 1.2 };
                // Follow the actual kerb back from the stop line. On a short or skew leg the
                // nominal stop line can still lie inside another arm of the intersection.
                let side = if leg.at_b != lh { 1.0 } else { -1.0 };
                let stop = if leg.at_b { r.trim[1] } else { r.trim[0] };
                let room = (r.length - r.trim[0] - r.trim[1]).clamp(0.0, 24.0);
                let spot = [side, -side].into_iter().find_map(|sign| {
                    let offset = if sign > 0.0 { right_edge + setback } else { left - setback };
                    (0..=(room * 2.0) as usize).find_map(|step| {
                        let d = stop + 0.5 * step as f32;
                        let (p, t) = geom::at(&r.centre, if leg.at_b { r.length - d } else { d });
                        let pos = p + v3(right(t)) * offset;
                        let clear = j.legs.iter().all(|other| {
                            let road = self.road(other.road).unwrap();
                            // At tangency the distance to the adjoining kerb is
                            // R + (R - setback) cos(angle between the arms).
                            let radius = crate::architect::junctions::RETURN_RADIUS;
                            let margin = if other.road == leg.road {
                                0.08
                            } else {
                                (radius + (radius - setback) * leg.heading.dot(other.heading)).max(1.0)
                            };
                            geom::project(&road.centre, xz(pos)).0 >= road.profile.half_carriageway(lh) + margin
                        });
                        clear.then_some((pos, if leg.at_b { -t } else { t }))
                    })
                });
                if let Some((pos, facing)) = spot {
                    v.push((j.id, k, pos, facing, conns));
                }
            }
        }
        v
    }

    /// What a signal head shows for its connectors at t.
    pub fn head_state(&self, j: JunctionId, conns: &[u16], t: f64) -> SignalState {
        let mut best = SignalState::Red;
        for &c in conns {
            let s = self.signal_state(ConnectorId { junction: j.0, idx: c }, t);
            best = match (best, s) {
                (_, SignalState::Green) | (SignalState::Green, _) => SignalState::Green,
                (_, SignalState::Permissive) | (SignalState::Permissive, _) => SignalState::Permissive,
                (_, SignalState::Yellow) | (SignalState::Yellow, _) => SignalState::Yellow,
                _ => best,
            };
        }
        best
    }
}

/// Markings to a kit-style serialisable spec, in coordinates relative to `origin`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MarkSpec {
    pub origin: [f32; 3],
    /// three corners per triangle
    pub v: Vec<[f32; 3]>,
    /// 0 white, 1 yellow, per triangle
    pub c: Vec<u8>,
}

impl MarkSpec {
    pub fn from(m: &Markings, origin: Vec3) -> MarkSpec {
        let mut s = MarkSpec { origin: origin.to_array(), ..Default::default() };
        for (t, p) in m.tris.iter().zip(&m.paint) {
            for v in t {
                s.v.push(geom::v3(*v - origin));
            }
            s.c.push(if *p == Paint::Yellow { 1 } else { 0 });
        }
        s
    }
}

/// The mesh of a markings spec (road paint material, normals up).
pub fn mark_mesh(s: &MarkSpec) -> Mesh {
    let mut m = Mesh::default();
    let white = crate::architect::kit::srgb([0.9, 0.9, 0.88]);
    let yellow = crate::architect::kit::srgb([0.9, 0.7, 0.15]);
    for (k, t) in s.v.chunks(3).enumerate() {
        if t.len() < 3 {
            break;
        }
        let col = if s.c.get(k).copied().unwrap_or(0) == 1 { yellow } else { white };
        let p = [Vec3::from(t[0]), Vec3::from(t[1]), Vec3::from(t[2])];
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        let [a, b, c] = p.map(|v| {
            // Site metres, so the wear lines up across adjoining paint triangles and meshes.
            let uv = [v.x + s.origin[0], v.z + s.origin[2]];
            m.vert(v, Vec3::Y, col, 0.0, uv, M_MARK, 1.0)
        });
        if n.y >= 0.0 {
            m.tri(a, b, c);
        } else {
            m.tri(a, c, b);
        }
    }
    m
}
