//! Per road: lanes by direction as offset polylines between the junction trims, neighbours for lane changes,
//! bridges and tunnels on each lane, sidewalks, mid-block crossings. Also re-linking lanes to the connectors of
//! the junctions at their ends.

use super::geom::{self, right};
use super::*;

impl RoadNetwork {
    /// The leg of junction `j` that is road `r`'s end (b end if `at_b`).
    pub fn leg(&self, j: JunctionId, r: RoadId, at_b: bool) -> Option<&Leg> {
        self.junction(j)?.legs.iter().find(|l| l.road == r && l.at_b == at_b)
    }

    /// Rebuild a road's lanes, sidewalks, mid-block crossings and kerbside parking from its centreline and the
    /// trims of the junctions at its ends.
    pub fn build_road(&mut self, rid: RoadId) {
        let lh = self.config.left_hand;
        let Some(r) = self.road(rid) else { return };
        let len = geom::length(&r.centre);
        let la = self.leg(r.a, rid, false).cloned();
        let lb = self.leg(r.b, rid, true).cloned();
        let (mut ta, mut tb) = (la.as_ref().map(|l| l.trim).unwrap_or(0.0), lb.as_ref().map(|l| l.trim).unwrap_or(0.0));
        if ta + tb > len - 1.0 {
            let k = ((len - 1.0).max(0.2)) / (ta + tb).max(1e-3);
            ta *= k;
            tb *= k;
        }
        let r = self.road(rid).unwrap();
        let p = r.profile.clone();
        let centre = geom::slice(&r.centre, ta, len - tb);
        let mut lanes: Vec<Lane> = vec![];
        if p.vehicles {
            for (fwd, n) in [(true, p.lanes_fwd), (false, p.lanes_back)] {
                for i in 0..n {
                    let o = p.lane_offset(fwd, i, lh);
                    let mut pts = geom::offset(&centre, o);
                    if !fwd {
                        pts.reverse();
                    }
                    let s = geom::cumulative(&pts);
                    let length = *s.last().unwrap_or(&0.0);
                    let structures = r
                        .structures
                        .iter()
                        .map(|sp| {
                            let (a, b) = if fwd { (sp.s0 - ta, sp.s1 - ta) } else { (len - tb - sp.s1, len - tb - sp.s0) };
                            (sp.kind, a.clamp(0.0, length), b.clamp(0.0, length))
                        })
                        .filter(|x| x.2 > x.1)
                        .collect();
                    lanes.push(Lane {
                        id: LaneId { road: rid.0, lane: lanes.len() as u16 },
                        dir: if fwd { Dir::Forward } else { Dir::Backward },
                        index: i,
                        width: p.lane_w,
                        speed_limit: p.speed,
                        offset: o,
                        points: pts,
                        s,
                        length,
                        from_junction: if fwd { r.a } else { r.b },
                        to_junction: if fwd { r.b } else { r.a },
                        left: None,
                        right: None,
                        opposing: None,
                        overtaking: false,
                        marked: p.marked,
                        stop_line: None,
                        structures,
                        successors: vec![],
                        predecessors: vec![],
                    });
                }
            }
            // neighbours: the kerb lane is index 0, on the right in right-hand traffic
            let nf = p.lanes_fwd as usize;
            let id_of = |fwd: bool, i: usize| LaneId { road: rid.0, lane: if fwd { i as u16 } else { (nf + i) as u16 } };
            for k in 0..lanes.len() {
                let fwd = lanes[k].dir == Dir::Forward;
                let i = lanes[k].index as usize;
                let n = if fwd { p.lanes_fwd } else { p.lanes_back } as usize;
                let kerbward = if i > 0 { Some(id_of(fwd, i - 1)) } else { None };
                let inward = if i + 1 < n { Some(id_of(fwd, i + 1)) } else { None };
                if lh {
                    lanes[k].left = kerbward;
                    lanes[k].right = inward;
                } else {
                    lanes[k].right = kerbward;
                    lanes[k].left = inward;
                }
                if !p.divided() && p.lanes_fwd > 0 && p.lanes_back > 0 && i + 1 == n {
                    let other_n = if fwd { p.lanes_back } else { p.lanes_fwd } as usize;
                    lanes[k].opposing = Some(id_of(!fwd, other_n - 1));
                    lanes[k].overtaking = p.lanes_fwd == 1 && p.lanes_back == 1 && (p.rank <= 2 || p.sidewalk_w < 0.5);
                }
            }
        }
        // sidewalks: from the crossing (or the junction's edge) at one end to the other
        let walk_at = |l: &Option<Leg>| match l {
            Some(l) if l.crossing.is_some() => l.edge + 1.5,
            Some(l) => l.edge,
            None => 0.0,
        };
        let (wa, wb) = (walk_at(&la).min(len * 0.45), walk_at(&lb).min(len * 0.45));
        let mut sidewalks = vec![];
        if p.vehicles && p.sidewalk_w > 0.2 {
            let (kl, kr) = p.kerbs(lh);
            let c = geom::slice(&r.centre, wa, len - wb);
            for (side, o) in [(-1i8, kl - p.sidewalk_w * 0.5), (1i8, kr + p.sidewalk_w * 0.5)] {
                sidewalks.push(Sidewalk { side, width: p.sidewalk_w, points: geom::offset(&c, o) });
            }
        } else if !p.vehicles {
            sidewalks.push(Sidewalk { side: 0, width: p.sidewalk_w.max(1.0), points: r.centre.clone() });
        }
        // mid-block crossings on long town streets
        let mut crossings = vec![];
        let sp = self.config.midblock_spacing_m;
        if sp > 10.0 && self.config.signals && r.since(SIGNALS_FROM) && p.vehicles && p.sidewalk_w > 0.2 && (2..=3).contains(&p.rank) {
            let run = len - ta - tb;
            let k = (run / sp).floor() as usize;
            if run > sp * 1.5 && k >= 1 {
                let (kl, kr) = p.kerbs(lh);
                for q in 1..=k {
                    let s = ta + run * q as f32 / (k + 1) as f32;
                    let (c, t) = geom::at(&r.centre, s);
                    let rt = right(t);
                    let pl = c + Vec3::new(rt.x * kl, 0.0, rt.y * kl);
                    let pr = c + Vec3::new(rt.x * kr, 0.0, rt.y * kr);
                    let id = CrossingId { owner: rid.0, idx: crossings.len() as u16, mid: true };
                    let lanes_hit = lanes.iter().map(|l| (l.id, geom::project(&l.points, geom::xz(c)).1)).collect();
                    let pelican = p.rank >= 3;
                    crossings.push(Crossing {
                        id,
                        kind: if pelican { CrossingKind::Signalised } else { CrossingKind::Zebra },
                        road: rid,
                        s,
                        points: [pl, pr],
                        width: 3.0,
                        lanes: lanes_hit,
                        signal: if pelican { Some(CrossingSignal::new(rid.0 as f64 * 7.0, (kr - kl) / 1.2)) } else { None },
                    });
                }
            }
        }
        let r = self.roads[rid.0 as usize].as_mut().unwrap();
        r.length = len;
        r.trim = [ta, tb];
        r.lanes = lanes;
        r.sidewalks = sidewalks;
        r.crossings = crossings;
    }

    /// Point the road's lanes at the connectors of the junctions at both ends, refresh connectors' `from_s`, and
    /// set stop lines from the approach control.
    pub fn relink(&mut self, rid: RoadId) {
        let Some(r) = self.road(rid) else { return };
        let (ja, jb) = (r.a, r.b);
        let lens: Vec<(LaneId, f32)> = r.lanes.iter().map(|l| (l.id, l.length)).collect();
        let mut succ: HashMap<LaneId, Vec<ConnectorId>> = HashMap::new();
        let mut pred: HashMap<LaneId, Vec<ConnectorId>> = HashMap::new();
        for j in [ja, jb] {
            let Some(jn) = self.junctions.get_mut(j.0 as usize).and_then(|x| x.as_mut()) else { continue };
            for c in jn.connectors.iter_mut() {
                if c.from.road == rid.0 {
                    if let Some((_, l)) = lens.iter().find(|x| x.0 == c.from) {
                        c.from_s = (l - c.from_back()).max(0.0);
                    }
                    succ.entry(c.from).or_default().push(c.id);
                }
                if c.to.road == rid.0 {
                    pred.entry(c.to).or_default().push(c.id);
                }
            }
        }
        let mut stops: Vec<Option<StopLine>> = vec![];
        let r = self.road(rid).unwrap();
        for l in &r.lanes {
            let at_b = l.dir == Dir::Forward;
            let ctl = self.leg(l.to_junction, rid, at_b).map(|g| g.control).unwrap_or(Control::None);
            stops.push(if ctl == Control::None || l.points.len() < 2 {
                None
            } else {
                let (p, t) = geom::at(&l.points, l.length);
                let rt = right(t) * (l.width * 0.5);
                Some(StopLine { s: l.length, points: [p - Vec3::new(rt.x, 0.0, rt.y), p + Vec3::new(rt.x, 0.0, rt.y)], control: ctl })
            });
        }
        let r = self.roads[rid.0 as usize].as_mut().unwrap();
        for (l, st) in r.lanes.iter_mut().zip(stops) {
            l.successors = succ.remove(&l.id).unwrap_or_default();
            l.predecessors = pred.remove(&l.id).unwrap_or_default();
            l.successors.sort();
            l.predecessors.sort();
            l.stop_line = st;
        }
    }
}

impl Connector {
    /// How far before the end of its lane this connector leaves it (off-ramps leave early).
    pub fn from_back(&self) -> f32 {
        self.from_back_m
    }
}
