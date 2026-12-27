//! Editing: move a junction, split a road into a new junction, add or remove a road. Each edit rebuilds only
//! the junctions it touches and their neighbours, the roads that meet there, and the lots served from them.

use super::geom::{self, xz};
use super::*;
use std::collections::BTreeSet;

/// One end of a road being added: an existing junction or a point (joined to a road it lands on, or a new dead end).
#[derive(Clone, Copy, Debug)]
pub enum End {
    Junction(JunctionId),
    Point(Vec3),
}

impl RoadNetwork {
    /// Rebuild what depends on these junctions: their legs and control, the roads meeting there (lanes, sidewalks,
    /// crossings, kerbside parking), their connectors and signals, and lots served from those roads.
    pub fn rebuild(&mut self, junctions: &[JunctionId]) -> Rebuilt {
        let t0 = std::time::Instant::now();
        let js: BTreeSet<JunctionId> = junctions.iter().copied().filter(|j| self.junction(*j).is_some()).collect();
        let mut inc: HashMap<JunctionId, Vec<RoadId>> = HashMap::new();
        for r in self.roads_iter() {
            if js.contains(&r.a) {
                inc.entry(r.a).or_default().push(r.id);
            }
            if js.contains(&r.b) && r.b != r.a {
                inc.entry(r.b).or_default().push(r.id);
            }
        }
        for &j in &js {
            let rs = inc.get(&j).cloned().unwrap_or_default();
            self.junction_geometry(j, &rs);
        }
        let roads: BTreeSet<RoadId> = inc.values().flatten().copied().collect();
        for &r in &roads {
            self.build_road(r);
        }
        // kerbside bays once every lane they must keep clear of is in place
        for &r in &roads {
            if let Some(rd) = self.roads.get_mut(r.0 as usize).and_then(|x| x.as_mut()) {
                rd.parking.clear();
            }
        }
        for &r in &roads {
            self.kerb_parking(r);
        }
        for &j in &js {
            if self.junction(j).is_some() {
                self.build_junction(j);
            }
        }
        for &r in &roads {
            self.relink(r);
        }
        // lots served from these roads (or whose lane is gone)
        let lots: Vec<u32> = self
            .lots
            .iter()
            .flatten()
            .filter(|l| match l.entry_lane {
                Some(lid) => roads.contains(&RoadId(lid.road)) || self.lane(lid).is_none(),
                None => true,
            } || roads.iter().any(|r| self.road(*r).map(|rd| rd.centre.iter().any(|p| xz(*p).distance(xz(l.centre)) < l.size.length() + 30.0)).unwrap_or(false)))
            .map(|l| l.id)
            .collect();
        for id in lots {
            self.build_lot(id);
        }
        // spaces that are gone free their cars
        let alive: std::collections::HashSet<SpaceId> = self.spaces_iter().map(|s| s.id).collect();
        self.occupancy.retain(|k, _| alive.contains(k));
        self.touched();
        Rebuilt { junctions: js.into_iter().collect(), roads: roads.into_iter().collect(), ms: t0.elapsed().as_secs_f32() * 1000.0 }
    }

    pub fn rebuild_all(&mut self) -> Rebuilt {
        let all: Vec<JunctionId> = self.junctions_iter().map(|j| j.id).collect();
        self.rebuild(&all)
    }

    fn neighbours(&self, j: JunctionId) -> Vec<JunctionId> {
        let mut v = vec![j];
        for r in self.roads_iter() {
            if r.a == j {
                v.push(r.b);
            }
            if r.b == j {
                v.push(r.a);
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// Move a junction; the roads that meet there bend to follow (over up to their whole length), and
    /// everything they carry is rebuilt. `ground` re-drapes the moved stretches on the land.
    pub fn move_junction(&mut self, j: JunctionId, to: Vec2, ground: Option<&dyn Fn(f32, f32) -> f32>) -> Result<Rebuilt, String> {
        let from = self.junction(j).ok_or("no such junction")?.pos;
        let d = to - xz(from);
        let new_y = ground.map(|g| g(to.x, to.y)).unwrap_or(from.y);
        let dy = new_y - from.y;
        for r in self.roads.iter_mut().flatten() {
            if r.a != j && r.b != j {
                continue;
            }
            let len = geom::length(&r.centre);
            let fall = len.min((d.length() * 3.0).max(40.0)).max(1e-3);
            let s = geom::cumulative(&r.centre);
            let n = r.centre.len();
            for (k, p) in r.centre.iter_mut().enumerate() {
                let mut w = 0.0f32;
                if r.a == j {
                    w = w.max(1.0 - s[k] / fall);
                }
                if r.b == j {
                    w = w.max(1.0 - (len - s[k]) / fall);
                }
                if w <= 0.0 {
                    continue;
                }
                let w = w * w * (3.0 - 2.0 * w); // smooth
                p.x += d.x * w;
                p.z += d.y * w;
                match ground {
                    Some(g) => p.y = p.y + (g(p.x, p.z) - p.y) * w.max(0.5),
                    None => p.y += dy * w,
                }
                if (r.a == j && k == 0) || (r.b == j && k == n - 1) {
                    *p = Vec3::new(to.x, new_y, to.y);
                }
            }
        }
        self.junctions[j.0 as usize].as_mut().unwrap().pos = Vec3::new(to.x, new_y, to.y);
        let set = self.neighbours(j);
        Ok(self.rebuild(&set))
    }

    /// Cut a road at distance s into two, with a new junction there. Returns the junction and the new road.
    pub fn split_road(&mut self, rid: RoadId, s: f32) -> Result<(JunctionId, RoadId), String> {
        let r = self.road(rid).ok_or("no such road")?.clone();
        let len = geom::length(&r.centre);
        if s < 1.0 || s > len - 1.0 {
            return Err(format!("split point {s:.1} m is too close to an end of a {len:.0} m road"));
        }
        let (p, _) = geom::at(&r.centre, s);
        let jid = JunctionId(self.junctions.len() as u32);
        self.junctions.push(Some(Junction { id: jid, pos: p, control_override: None, signal_config: None, kind: None, control: None, legs: vec![], polygon: vec![], connectors: vec![], crossings: vec![], signal: None, banned: vec![], corners: vec![] }));
        let nid = RoadId(self.roads.len() as u32);
        let first = geom::slice(&r.centre, 0.0, s);
        let second = geom::slice(&r.centre, s, len);
        let split_spans = |lo: f32, hi: f32| r.structures.iter().filter(|sp| sp.s1 > lo && sp.s0 < hi).map(|sp| Span { kind: sp.kind, s0: (sp.s0 - lo).max(0.0), s1: (sp.s1 - lo).min(hi - lo) }).collect::<Vec<_>>();
        let mut nr = r.clone();
        nr.id = nid;
        nr.a = jid;
        nr.centre = second;
        nr.ease[0] = 0.0;
        nr.structures = split_spans(s, len);
        nr.lanes = vec![];
        {
            let old = self.roads[rid.0 as usize].as_mut().unwrap();
            old.b = jid;
            old.centre = first;
            old.ease[1] = 0.0;
            old.structures = split_spans(0.0, s);
        }
        self.roads.push(Some(nr));
        // rules and closures follow the half they were about
        for t in self.turn_rules.iter_mut() {
            if t.junction == r.b {
                if t.from == rid {
                    t.from = nid;
                }
                if t.to == rid {
                    t.to = nid;
                }
            }
        }
        let extra: Vec<Closure> = self
            .closures
            .iter()
            .filter_map(|c| match c.target {
                ClosureTarget::Road(x) if x == rid => Some(Closure { target: ClosureTarget::Road(nid), ..c.clone() }),
                ClosureTarget::Lane(l) if l.road == rid.0 => Some(Closure { target: ClosureTarget::Lane(LaneId { road: nid.0, lane: l.lane }), ..c.clone() }),
                _ => None,
            })
            .collect();
        for mut c in extra {
            self.next_closure += 1;
            c.id = self.next_closure;
            self.closures.push(c);
        }
        Ok((jid, nid))
    }

    /// Join `drop` into `keep`: roads that ended at `drop` end at `keep`.
    fn merge_junctions(&mut self, keep: JunctionId, drop: JunctionId) {
        if keep == drop {
            return;
        }
        let kp = self.junction(keep).unwrap().pos;
        for r in self.roads.iter_mut().flatten() {
            if r.a == drop {
                r.a = keep;
                r.centre[0] = kp;
            }
            if r.b == drop {
                r.b = keep;
                let n = r.centre.len();
                r.centre[n - 1] = kp;
            }
        }
        self.junctions[drop.0 as usize] = None;
    }

    /// Make (or find) a junction at a point: an existing junction within reach, the crossing of two roads, or a
    /// new junction on the nearest road. `control` sets how it is controlled.
    pub fn create_intersection(&mut self, p: Vec2, control: Option<Control>) -> Result<(JunctionId, Rebuilt), String> {
        let lh = self.config.left_hand;
        if let Some(j) = self.junctions_iter().filter(|j| xz(j.pos).distance(p) < 4.0).min_by(|a, b| xz(a.pos).distance(p).total_cmp(&xz(b.pos).distance(p))).map(|j| j.id) {
            if control.is_some() {
                self.junctions[j.0 as usize].as_mut().unwrap().control_override = control;
            }
            let set = self.neighbours(j);
            return Ok((j, self.rebuild(&set)));
        }
        let mut near: Vec<(RoadId, f32, f32)> = self.roads_iter().map(|r| (r.id, geom::project(&r.centre, p))).filter(|(_, (d, s, _))| *d < 10.0 && *s > 1.0).map(|(id, (d, s, _))| (id, d, s)).collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        let Some(&(r0, d0, s0)) = near.first() else { return Err(format!("no road within 10 m of [{:.1}, {:.1}]", p.x, p.y)) };
        if d0 > self.road(r0).unwrap().profile.half_width(lh).max(3.0) {
            return Err(format!("the nearest road is {d0:.1} m away; pick a point on it"));
        }
        let (j, _) = self.split_road(r0, s0)?;
        let mut touched = vec![j];
        // a second road crossing here joins the same junction
        if let Some(&(r1, _, _)) = near.iter().find(|x| x.0 != r0 && x.1 < 6.0) {
            let jp = xz(self.junction(j).unwrap().pos);
            let (d1, s1, _) = geom::project(&self.road(r1).unwrap().centre, jp);
            if d1 < 6.0 {
                if let Ok((j2, _)) = self.split_road(r1, s1) {
                    self.merge_junctions(j, j2);
                }
            }
        }
        if control.is_some() {
            self.junctions[j.0 as usize].as_mut().unwrap().control_override = control;
        }
        touched.extend(self.neighbours(j));
        touched.sort();
        touched.dedup();
        let rb = self.rebuild(&touched);
        Ok((j, rb))
    }

    fn end_junction(&mut self, e: End) -> Result<JunctionId, String> {
        match e {
            End::Junction(j) => self.junction(j).map(|x| x.id).ok_or_else(|| "no such junction".to_string()),
            End::Point(p) => {
                if let Some(j) = self.junctions_iter().find(|j| xz(j.pos).distance(xz(p)) < 4.0).map(|j| j.id) {
                    return Ok(j);
                }
                let lh = self.config.left_hand;
                let hit = self.roads_iter().map(|r| (r.id, geom::project(&r.centre, xz(p)), r.profile.half_width(lh))).filter(|(_, (d, _, _), hw)| *d < hw.max(2.0)).min_by(|a, b| (a.1).0.total_cmp(&(b.1).0));
                if let Some((rid, (_, s, _), _)) = hit
                    && let Ok((j, _)) = self.split_road(rid, s) {
                        return Ok(j);
                    }
                let jid = JunctionId(self.junctions.len() as u32);
                self.junctions.push(Some(Junction { id: jid, pos: p, control_override: None, signal_config: None, kind: None, control: None, legs: vec![], polygon: vec![], connectors: vec![], crossings: vec![], signal: None, banned: vec![], corners: vec![] }));
                Ok(jid)
            }
        }
    }

    /// Add a road between two ends (junctions or points). `via` are optional points in between; the input gives
    /// the class and cross-section (its `points` are ignored).
    pub fn add_road(&mut self, a: End, b: End, via: &[Vec3], input: &RoadInput, ground: &dyn Fn(f32, f32) -> f32) -> Result<(RoadId, Rebuilt), String> {
        let ja = self.end_junction(a)?;
        let jb = self.end_junction(b)?;
        if ja == jb {
            return Err("both ends are the same junction".into());
        }
        let (pa, pb) = (self.junction(ja).unwrap().pos, self.junction(jb).unwrap().pos);
        let mut pts = vec![pa];
        pts.extend_from_slice(via);
        pts.push(pb);
        let mut pts = geom::densify(&pts, 6.0);
        let n = pts.len();
        for p in pts.iter_mut().take(n - 1).skip(1) {
            p.y = ground(p.x, p.z);
        }
        let len = geom::length(&pts);
        let mut structures = vec![];
        for b in &input.bridges {
            structures.push(Span { kind: StructureKind::Bridge, s0: b[0].max(0.0), s1: b[1].min(len) });
        }
        for b in &input.tunnels {
            structures.push(Span { kind: StructureKind::Tunnel, s0: b[0].max(0.0), s1: b[1].min(len) });
        }
        let id = RoadId(self.roads.len() as u32);
        self.roads.push(Some(Road {
            id,
            name: if input.name.is_empty() { format!("road {}", id.0) } else { input.name.clone() },
            profile: input.profile(self.config.parking && input.year.is_none_or(|y| y >= PARKING_FROM)),
            a: ja,
            b: jb,
            centre: pts,
            structures,
            source: if input.source.is_empty() { "tool".into() } else { input.source.clone() },
            surface: input.surface.clone().unwrap_or_else(|| "asphalt".into()),
            year: input.year,
            ease: input.ease,
            length: 0.0,
            trim: [0.0; 2],
            lanes: vec![],
            sidewalks: vec![],
            crossings: vec![],
            parking: vec![],
        }));
        let mut set = self.neighbours(ja);
        set.extend(self.neighbours(jb));
        set.sort();
        set.dedup();
        Ok((id, self.rebuild(&set)))
    }

    /// Remove a road; junctions left with nothing go too.
    pub fn remove_road(&mut self, rid: RoadId) -> Result<Rebuilt, String> {
        let r = self.road(rid).ok_or("no such road")?;
        let (a, b) = (r.a, r.b);
        let mut set = self.neighbours(a);
        set.extend(self.neighbours(b));
        self.roads[rid.0 as usize] = None;
        self.turn_rules.retain(|t| t.from != rid && t.to != rid);
        self.closures.retain(|c| !matches!(c.target, ClosureTarget::Road(x) if x == rid) && !matches!(c.target, ClosureTarget::Lane(l) if l.road == rid.0));
        for j in [a, b] {
            if self.roads_at(j).is_empty() {
                self.junctions[j.0 as usize] = None;
            }
        }
        set.sort();
        set.dedup();
        Ok(self.rebuild(&set))
    }
}
