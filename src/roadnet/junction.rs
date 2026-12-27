//! Junctions: legs and trims, how the junction is controlled, connector lanes for each allowed movement (with
//! turn restrictions), conflict points and who gives way, pedestrian crossings on the legs, sidewalk corners,
//! the paved outline, and the on/off ramps of interchanges.

use super::geom::{self, right, xz};
use super::*;

/// Grade-separated connectors of an interchange: acceleration and deceleration lane lengths by rank.
fn ramp_length(rank: u8) -> f32 {
    if rank >= 5 { 250.0 } else { 170.0 }
}

impl RoadNetwork {
    /// Legs, kind, control and trims of a junction from the roads that meet there.
    pub fn junction_geometry(&mut self, jid: JunctionId, roads: &[RoadId]) {
        let lh = self.config.left_hand;
        let mut legs: Vec<Leg> = vec![];
        let mut info: Vec<(f32, f32, bool, bool, f32)> = vec![]; // (half width, length, has sidewalk, vehicles, lanes in)
        for &rid in roads {
            let Some(r) = self.road(rid) else { continue };
            let len = geom::length(&r.centre);
            for at_b in [false, true] {
                if (if at_b { r.b } else { r.a }) != jid {
                    continue;
                }
                // (measured past the last few metres: those run to the middle of the junction, which lies a little off a
                // road's own line where several cross almost in one point, and a crossroads would pass for a slant)
                let (near, far) = if len > 40.0 { (8.0, 18.0) } else { (0.0, (len * 0.5).min(10.0)) };
                let from = |s: f32| geom::at(&r.centre, if at_b { len - s } else { s }).0;
                let (p0, p1) = (from(near), from(far));
                let heading = xz(p1 - p0).normalize_or(Vec2::X);
                legs.push(Leg { road: rid, at_b, heading, trim: 0.0, edge: 0.0, rank: r.profile.rank, major: false, control: Control::None, crossing: None });
                info.push((r.profile.half_width(lh), len, r.profile.vehicles && r.profile.sidewalk_w > 0.2, r.profile.vehicles, if at_b { r.profile.lanes_fwd } else { r.profile.lanes_back } as f32));
            }
        }
        // counterclockwise on the map is clockwise in x/z (z south); any consistent order works
        let mut order: Vec<usize> = (0..legs.len()).collect();
        order.sort_by(|&a, &b| legs[a].heading.y.atan2(legs[a].heading.x).total_cmp(&legs[b].heading.y.atan2(legs[b].heading.x)));
        let legs: Vec<Leg> = order.iter().map(|&k| legs[k].clone()).collect();
        let info: Vec<_> = order.iter().map(|&k| info[k]).collect();
        let n = legs.len();
        let veh: Vec<usize> = (0..n).filter(|&k| info[k].3).collect();
        if n == 0 {
            if let Some(x) = self.junctions.get_mut(jid.0 as usize) {
                *x = None;
            }
            return;
        }
        let Some(j) = self.junction(jid) else { return };
        let control_override = j.control_override;
        let mut legs = legs;
        // the older place rules where roads of two times meet
        let signs = self.config.signals && veh.iter().all(|&k| self.road(legs[k].road).is_none_or(|r| r.since(SIGNALS_FROM)));
        // ---- kind and control
        let ranks: Vec<u8> = veh.iter().map(|&k| legs[k].rank).collect();
        let kind = if n == 1 {
            JunctionKind::DeadEnd
        } else if n == 2 {
            JunctionKind::Continuation
        } else if veh.len() >= 3 && ranks.iter().any(|&r| r >= 4) && ranks.iter().any(|&r| r < 4) {
            JunctionKind::Interchange
        } else if control_override == Some(Control::Roundabout) || (veh.len() >= 5 && signs && control_override.is_none()) {
            JunctionKind::Roundabout
        } else {
            JunctionKind::Intersection
        };
        // the major road: the straightest pair of the highest classes
        if veh.len() >= 2 {
            let mut best = (i32::MIN, 0, 0);
            for (x, &a) in veh.iter().enumerate() {
                for &b in &veh[x + 1..] {
                    let straight = -legs[a].heading.dot(legs[b].heading); // 1 = opposite
                    let score = (legs[a].rank as i32 + legs[b].rank as i32) * 100 + (straight * 50.0) as i32;
                    if score > best.0 {
                        best = (score, a, b);
                    }
                }
            }
            let (a, b) = (best.1, best.2);
            let top = legs[a].rank.min(legs[b].rank);
            legs[a].major = true;
            legs[b].major = true;
            for &k in &veh {
                if legs[k].rank > top {
                    legs[k].major = true;
                }
            }
        }
        let urban = info.iter().any(|i| i.2);
        let max_major = veh.iter().filter(|&&k| legs[k].major).map(|&k| legs[k].rank).max().unwrap_or(0);
        let max_minor = veh.iter().filter(|&&k| !legs[k].major).map(|&k| legs[k].rank).max();
        let control = match (kind, control_override) {
            (JunctionKind::DeadEnd | JunctionKind::Continuation, _) => Control::None,
            (JunctionKind::Roundabout, _) => Control::Roundabout,
            (JunctionKind::Interchange, _) => Control::Yield,
            (_, Some(c)) => c,
            _ if !signs => Control::None,
            _ => match max_minor {
                None => Control::None,
                Some(mn) if max_major >= 3 && mn >= 3 => Control::Signal,
                Some(2) if max_major >= 3 && urban && veh.len() >= 4 => Control::Signal,
                Some(mn) if max_major >= 3 && mn == 2 => Control::Stop,
                Some(_) if max_major >= 3 => Control::Yield,
                Some(2) if max_major == 2 && veh.len() >= 4 && urban => Control::AllWayStop,
                Some(2) if max_major == 2 => Control::Yield,
                Some(_) if max_major == 2 => Control::Yield,
                _ => Control::None,
            },
        };
        for &k in &veh {
            legs[k].control = match control {
                Control::Signal | Control::AllWayStop | Control::Roundabout => control,
                Control::Stop | Control::Yield => {
                    if kind == JunctionKind::Interchange {
                        if legs[k].rank >= 4 { Control::None } else { Control::Yield }
                    } else if legs[k].major {
                        Control::None
                    } else {
                        control
                    }
                }
                Control::None => Control::None,
            };
        }
        // ---- trims
        for i in 0..n {
            let (hwi, leni, walk_i, _, _) = info[i];
            let mut d = 0.0f32;
            if n >= 3 || (n == 2 && legs[0].heading.dot(legs[1].heading) > -0.7) {
                for k in 0..n {
                    if k == i {
                        continue;
                    }
                    let hwk = info[k].0;
                    let c = legs[i].heading.dot(legs[k].heading).clamp(-1.0, 1.0);
                    let th = c.acos();
                    if th > 160f32.to_radians() {
                        continue;
                    }
                    let th = th.max(20f32.to_radians());
                    d = d.max((hwk + hwi * th.cos().abs()) / th.sin());
                }
            }
            if kind == JunctionKind::Roundabout {
                d = d.max(info.iter().map(|x| x.0).fold(0.0, f32::max) * 2.0 + 6.0);
            }
            let ease = self.road(legs[i].road).map_or(0.0, |r| r.ease[usize::from(legs[i].at_b)]);
            // (where it narrows or widens at its end, its lanes and pavements stop before that)
            let d = if n <= 2 { d.max(ease) } else { d };
            let cap = leni * 0.45;
            let edge = d.min(if n <= 2 { 60.0 } else { 35.0 }).min(cap);
            let crossing = kind != JunctionKind::Continuation && kind != JunctionKind::DeadEnd && kind != JunctionKind::Interchange && walk_i && info.iter().enumerate().filter(|(k, _)| *k != i).any(|(_, x)| x.2) && signs;
            let lane_change = n == 2 && (info[0].4 != info[1 - i.min(1)].4);
            let extra = if crossing { 4.0 } else if n == 2 { if lane_change { 3.0 } else { 1.0 } } else if n == 1 { 0.0 } else { 0.5 };
            legs[i].edge = edge;
            legs[i].trim = (edge + extra).min(cap.max(0.5));
            legs[i].crossing = if crossing { Some(CrossingId { owner: jid.0, idx: 0, mid: false }) } else { None };
        }
        // crossing ids in leg order
        let mut x = 0u16;
        for l in legs.iter_mut() {
            if l.crossing.is_some() {
                l.crossing = Some(CrossingId { owner: jid.0, idx: x, mid: false });
                x += 1;
            }
        }
        let j = self.junctions[jid.0 as usize].as_mut().unwrap();
        j.legs = legs;
        j.kind = Some(kind);
        j.control = Some(control);
    }

    /// In- and out-lanes of a leg: (in lanes ordered kerb first, out lanes ordered kerb first).
    fn leg_lanes(&self, leg: &Leg) -> (Vec<LaneId>, Vec<LaneId>) {
        let Some(r) = self.road(leg.road) else { return (vec![], vec![]) };
        let (din, dout) = if leg.at_b { (Dir::Forward, Dir::Backward) } else { (Dir::Backward, Dir::Forward) };
        let mut i: Vec<&Lane> = r.lanes.iter().filter(|l| l.dir == din).collect();
        let mut o: Vec<&Lane> = r.lanes.iter().filter(|l| l.dir == dout).collect();
        i.sort_by_key(|l| l.index);
        o.sort_by_key(|l| l.index);
        (i.iter().map(|l| l.id).collect(), o.iter().map(|l| l.id).collect())
    }

    fn turn_allowed(&self, jid: JunctionId, from: RoadId, to: RoadId) -> Option<bool> {
        self.turn_rules.iter().rev().find(|t| t.junction == jid && t.from == from && t.to == to).map(|t| t.allow)
    }

    /// Connectors, conflicts, crossings, corners, outline and signals of a junction (after its legs and the
    /// lanes of its roads are built).
    pub fn build_junction(&mut self, jid: JunctionId) {
        let lh = self.config.left_hand;
        let Some(j) = self.junction(jid) else { return };
        let legs = j.legs.clone();
        let kind = j.kind.unwrap_or(JunctionKind::Intersection);
        let centre = j.pos;
        let lanes_of: Vec<(Vec<LaneId>, Vec<LaneId>)> = legs.iter().map(|l| self.leg_lanes(l)).collect();
        let mut conns: Vec<Connector> = vec![];
        let mut banned: Vec<BannedTurn> = vec![];
        let ring_r = legs.iter().map(|l| l.edge).fold(f32::MAX, f32::min).clamp(5.0, 40.0) * 0.75;
        let near = if lh { Movement::Left } else { Movement::Right };
        let far = if lh { Movement::Right } else { Movement::Left };
        let n = legs.len();
        for (li, leg) in legs.iter().enumerate() {
            let (ins, _) = &lanes_of[li];
            if ins.is_empty() {
                continue;
            }
            let in_dir = -leg.heading;
            // movements to each out leg
            let mut moves: Vec<(usize, Movement, f32)> = vec![];
            for (lo, out) in legs.iter().enumerate() {
                if lanes_of[lo].1.is_empty() {
                    continue;
                }
                let ang = geom::turn(in_dir, out.heading);
                let mv = if lo == li {
                    Movement::UTurn
                } else if kind == JunctionKind::Continuation {
                    Movement::Straight
                } else if ang.abs() < 35f32.to_radians() {
                    Movement::Straight
                } else if ang > 0.0 {
                    Movement::Right
                } else if ang.abs() > 165f32.to_radians() && n > 2 {
                    Movement::UTurn
                } else {
                    Movement::Left
                };
                // turn restrictions
                let rule = self.turn_allowed(jid, leg.road, out.road);
                let mut why: Option<String> = None;
                if mv == Movement::UTurn && !matches!(kind, JunctionKind::DeadEnd | JunctionKind::Roundabout) {
                    why = Some("no U-turns except at dead ends and roundabouts".into());
                }
                if kind == JunctionKind::Interchange && leg.rank >= 4 && out.rank >= 4 && mv != Movement::Straight && mv != Movement::UTurn {
                    why = Some("motorways turn only by ramps".into());
                }
                if kind == JunctionKind::Interchange && leg.rank >= 4 && mv == Movement::UTurn {
                    why = Some("no U-turns on a motorway".into());
                }
                if let Some(allow) = rule {
                    why = if allow { None } else { Some("turn rule".into()) };
                }
                if let Some(reason) = why {
                    banned.push(BannedTurn { from: leg.road, to: out.road, movement: mv, reason });
                    continue;
                }
                moves.push((lo, mv, ang));
            }
            // several straight candidates: only the straightest is straight
            let straight: Vec<usize> = (0..moves.len()).filter(|&k| moves[k].1 == Movement::Straight).collect();
            if straight.len() > 1 && kind != JunctionKind::Continuation {
                let best = *straight.iter().min_by(|&&a, &&b| moves[a].2.abs().total_cmp(&moves[b].2.abs())).unwrap();
                for k in straight {
                    if k != best {
                        moves[k].1 = if moves[k].2 > 0.0 { Movement::Right } else { Movement::Left };
                    }
                }
            }
            // ---- interchanges: ramps
            if kind == JunctionKind::Interchange {
                for &(lo, mv, _) in &moves {
                    let out = &legs[lo];
                    let (_, outs) = &lanes_of[lo];
                    if leg.rank >= 4 && out.rank < 4 {
                        // off-ramp from the kerb lane
                        conns.push(self.ramp(jid, ins[0], outs[0], false, ramp_length(leg.rank)));
                    } else if leg.rank < 4 && out.rank >= 4 {
                        conns.push(self.ramp(jid, ins[0], outs[0], true, ramp_length(out.rank)));
                    } else {
                        let gs = leg.rank < 4;
                        for (a, b) in self.map_lanes(ins, outs, mv, near, far) {
                            let mut c = self.make_connector(jid, a, b, mv, centre, kind, ring_r);
                            c.grade_separated = gs;
                            conns.push(c);
                        }
                    }
                }
                continue;
            }
            // ---- lane assignment: kerb lanes take near turns, inner lanes far turns, straight in between
            let has = |m: Movement| moves.iter().any(|x| x.1 == m);
            let ni = ins.len();
            let mut per_lane: Vec<Vec<usize>> = vec![vec![]; ni];
            for (k, &(_, mv, _)) in moves.iter().enumerate() {
                let lanes: Vec<usize> = if ni == 1 {
                    vec![0]
                } else if mv == near {
                    if has(Movement::Straight) { vec![0] } else { (0..ni.div_ceil(2)).collect() }
                } else if mv == far || mv == Movement::UTurn {
                    if has(Movement::Straight) { vec![ni - 1] } else { (ni / 2..ni).collect() }
                } else if ni == 2 {
                    vec![0, 1]
                } else if has(far) {
                    (0..ni - 1).collect()
                } else {
                    (0..ni).collect()
                };
                for l in lanes {
                    per_lane[l].push(k);
                }
            }
            // no lane without a way on
            for l in 0..ni {
                if per_lane[l].is_empty() && !moves.is_empty() {
                    let pick = (0..moves.len()).min_by_key(|&k| match moves[k].1 {
                        Movement::Straight => 0,
                        m if m == near => if l == 0 { 1 } else { 2 },
                        _ => 3,
                    });
                    per_lane[l].push(pick.unwrap());
                }
            }
            for (k, &(lo, mv, _)) in moves.iter().enumerate() {
                let my: Vec<LaneId> = (0..ni).filter(|l| per_lane[*l].contains(&k)).map(|l| ins[l]).collect();
                let (_, outs) = &lanes_of[lo];
                for (a, b) in self.map_lanes(&my, outs, mv, near, far) {
                    conns.push(self.make_connector(jid, a, b, mv, centre, kind, ring_r));
                }
            }
        }
        self.serve_every_lane(jid, &lanes_of, &mut conns, centre, kind, ring_r);
        for (k, c) in conns.iter_mut().enumerate() {
            c.id = ConnectorId { junction: jid.0, idx: k as u16 };
        }
        // ---- control and priority
        let leg_of_lane = |l: LaneId| legs.iter().position(|g| g.road.0 == l.road);
        for c in conns.iter_mut() {
            let lg = leg_of_lane(c.from).map(|k| &legs[k]);
            c.control = lg.map(|g| g.control).unwrap_or(Control::None);
            let base = match (kind, lg) {
                (JunctionKind::Roundabout, _) => 2,
                (JunctionKind::Interchange, Some(g)) if g.rank >= 4 => 4,
                (_, Some(g)) if g.major || c.control == Control::Signal || c.control == Control::AllWayStop => 4,
                _ => 2,
            };
            let bonus = match c.movement {
                Movement::Straight => 2,
                m if m == near => 1,
                _ => 0,
            };
            c.priority = base + bonus;
            if c.control == Control::Signal {
                c.signal = Some(jid);
            }
        }
        // ---- conflicts
        let m = conns.len();
        let mut found: Vec<Vec<Conflict>> = vec![vec![]; m];
        for a in 0..m {
            for b in a + 1..m {
                let (ca, cb) = (&conns[a], &conns[b]);
                if ca.from == cb.from {
                    continue;
                }
                let hit = if ca.to == cb.to && (ca.to_s - cb.to_s).abs() < 1.0 {
                    let pa = *ca.points.last().unwrap();
                    Some((ConflictKind::Merge, pa, ca.length, cb.length))
                } else if ca.grade_separated != cb.grade_separated || (ca.grade_separated && cb.grade_separated && kind == JunctionKind::Interchange) {
                    None
                } else {
                    geom::poly_hit(&ca.points, &cb.points).map(|(p, sa, sb)| (ConflictKind::Cross, p, sa, sb))
                };
                let Some((kk, p, sa, sb)) = hit else { continue };
                // who gives way
                let a_yields = if kind == JunctionKind::Roundabout {
                    sa < sb
                } else if ca.priority != cb.priority {
                    ca.priority < cb.priority
                } else {
                    // priority to the right (left in left-hand traffic)
                    let (pa, ta) = (ca.points[0], xz(ca.points[1] - ca.points[0]).normalize_or(Vec2::X));
                    let side = xz(cb.points[0] - pa).dot(right(ta));
                    if lh { side < 0.0 } else { side > 0.0 }
                };
                found[a].push(Conflict { other: cb.id, kind: kk, point: p, s_self: sa, s_other: sb, yields: a_yields });
                found[b].push(Conflict { other: ca.id, kind: kk, point: p, s_self: sb, s_other: sa, yields: !a_yields });
            }
        }
        for (c, f) in conns.iter_mut().zip(found) {
            c.conflicts = f;
        }
        // ---- crossings on the legs
        let mut crossings: Vec<Crossing> = vec![];
        for leg in &legs {
            let Some(id) = leg.crossing else { continue };
            let Some(r) = self.road(leg.road) else { continue };
            let len = geom::length(&r.centre);
            let s_mid = leg.edge + 1.5;
            let s = if leg.at_b { len - s_mid } else { s_mid };
            let (c, t) = geom::at(&r.centre, s);
            let rt = right(t);
            let (kl, kr) = r.profile.kerbs(lh);
            let kind_x = match leg.control {
                Control::Signal => CrossingKind::Signalised,
                Control::None => CrossingKind::Unmarked,
                _ => CrossingKind::Zebra,
            };
            crossings.push(Crossing { id, kind: kind_x, road: leg.road, s, points: [c + Vec3::new(rt.x * kl, 0.0, rt.y * kl), c + Vec3::new(rt.x * kr, 0.0, rt.y * kr)], width: 3.0, lanes: vec![], signal: None });
        }
        for c in conns.iter_mut() {
            for x in &crossings {
                if let Some((_, s, _)) = geom::poly_hit(&c.points, &x.points) {
                    c.crossings.push((x.id, s));
                }
            }
        }
        // ---- sidewalk corners: join the nearest free sidewalk ends of neighbouring legs
        let mut ends: Vec<Vec<Vec3>> = vec![];
        for leg in &legs {
            let mut e = vec![];
            if let Some(r) = self.road(leg.road) {
                for sw in &r.sidewalks {
                    if sw.points.len() >= 2 {
                        e.push(if leg.at_b { *sw.points.last().unwrap() } else { sw.points[0] });
                    }
                }
            }
            ends.push(e);
        }
        let mut corners = vec![];
        let mut used: std::collections::HashSet<(usize, usize)> = Default::default();
        let with: Vec<usize> = (0..n).filter(|&k| !ends[k].is_empty()).collect();
        if with.len() == 1 && ends[with[0]].len() == 2 && n == 1 {
            // round the turning place, where there is one
            let (a, b) = (ends[with[0]][0], ends[with[0]][1]);
            let mut way = vec![a];
            if let Some((c, out, radius)) = self.turning_place(jid) {
                let side = (xz(a) - xz(b)).normalize_or_zero();
                let walk = self.road(legs[0].road).map_or(1.5, |r| r.profile.sidewalk_w);
                way.extend((0..=8).map(|i| 115f32.to_radians() * (1.0 - i as f32 / 4.0)).map(|t| c + (out * t.cos() + side * t.sin()) * (radius + walk * 0.5)).map(|q| Vec3::new(q.x, (a.y + b.y) * 0.5, q.y)));
            }
            way.push(b);
            corners.extend(way.windows(2).map(|w| [w[0], w[1]]));
        }
        if with.len() >= 2 {
            let pairs = if with.len() == 2 { 2 } else { with.len() };
            for q in 0..pairs {
                let (a, b) = (with[q % with.len()], with[(q + 1) % with.len()]);
                let mut best: Option<(f32, usize, usize)> = None;
                for (x, pa) in ends[a].iter().enumerate() {
                    if used.contains(&(a, x)) {
                        continue;
                    }
                    for (y, pb) in ends[b].iter().enumerate() {
                        if used.contains(&(b, y)) || (a == b && x == y) {
                            continue;
                        }
                        let d = pa.distance(*pb);
                        if best.is_none_or(|bb| d < bb.0) {
                            best = Some((d, x, y));
                        }
                    }
                }
                if let Some((_, x, y)) = best {
                    used.insert((a, x));
                    used.insert((b, y));
                    corners.push([ends[a][x], ends[b][y]]);
                }
            }
        }
        // ---- outline: the kerb corners at the edge of the paved area
        let mut polygon = vec![];
        for leg in &legs {
            let Some(r) = self.road(leg.road) else { continue };
            let len = geom::length(&r.centre);
            let s = if leg.at_b { len - leg.edge } else { leg.edge };
            let (c, t) = geom::at(&r.centre, s);
            let rt = right(t);
            let (kl, kr) = r.profile.kerbs(lh);
            let (a, b) = (c + Vec3::new(rt.x * kl, 0.0, rt.y * kl), c + Vec3::new(rt.x * kr, 0.0, rt.y * kr));
            // keep the outline going round the same way: the leg's right side (seen leaving) first
            if leg.at_b {
                polygon.push(a);
                polygon.push(b);
            } else {
                polygon.push(b);
                polygon.push(a);
            }
        }
        let control = self.junction(jid).and_then(|j| j.control).unwrap_or(Control::None);
        let cfg = self.junction(jid).and_then(|j| j.signal_config.clone());
        let j = self.junctions[jid.0 as usize].as_mut().unwrap();
        j.connectors = conns;
        j.banned = banned;
        j.crossings = crossings;
        j.corners = corners;
        j.polygon = polygon;
        j.signal = None;
        if control == Control::Signal {
            let ctl = signals::plan(self, jid, cfg.as_ref());
            self.junctions[jid.0 as usize].as_mut().unwrap().signal = Some(ctl);
        }
    }

    /// Turns take the kerb lane or the inner lane, so where no traffic goes straight into a road (a fork, a road that
    /// widens at the junction, a motorway that starts at its ramps) some of its lanes would have no way in, or no way
    /// on. Those share the movement of the nearest lane beside them that has one.
    #[allow(clippy::too_many_arguments)]
    fn serve_every_lane(&self, jid: JunctionId, lanes_of: &[(Vec<LaneId>, Vec<LaneId>)], conns: &mut Vec<Connector>, centre: Vec3, kind: JunctionKind, ring_r: f32) {
        for (ins, outs) in lanes_of {
            for (lanes, entering) in [(ins, false), (outs, true)] {
                let end = |c: &Connector| if entering { c.to } else { c.from };
                for (k, &lane) in lanes.iter().enumerate() {
                    if conns.iter().any(|c| end(c) == lane) {
                        continue;
                    }
                    let beside = |c: &Connector| lanes.iter().position(|&l| l == end(c)).map(|i| i.abs_diff(k));
                    let model = conns.iter().filter_map(|c| beside(c).map(|d| (d, c.movement != Movement::Straight, c))).min_by_key(|m| (m.0, m.1)).map(|m| (m.2.from, m.2.to, m.2.movement, m.2.grade_separated));
                    let Some((from, to, mv, separated)) = model else { continue };
                    let (from, to) = if entering { (from, lane) } else { (lane, to) };
                    let mut c = self.make_connector(jid, from, to, mv, centre, kind, ring_r);
                    c.grade_separated = separated;
                    conns.push(c);
                }
            }
        }
    }

    /// Pairs (in lane, out lane) for one movement (lanes ordered kerb first).
    fn map_lanes(&self, ins: &[LaneId], outs: &[LaneId], mv: Movement, near: Movement, far: Movement) -> Vec<(LaneId, LaneId)> {
        let (a, b) = (ins.len(), outs.len());
        if a == 0 || b == 0 {
            return vec![];
        }
        let mut v = vec![];
        if mv == near {
            for (k, &l) in ins.iter().enumerate() {
                v.push((l, outs[k.min(b - 1)]));
            }
        } else if mv == far || mv == Movement::UTurn {
            for (k, &l) in ins.iter().rev().enumerate() {
                v.push((l, outs[b - 1 - k.min(b - 1)]));
            }
        } else {
            let mut reached = vec![false; b];
            for (k, &l) in ins.iter().enumerate() {
                let o = if a == b {
                    k
                } else if a == 1 {
                    0
                } else {
                    ((k as f32) * (b as f32 - 1.0) / (a as f32 - 1.0)).round() as usize
                };
                let o = o.min(b - 1);
                reached[o] = true;
                v.push((l, outs[o]));
            }
            // a lane gained: fed from the nearest lane
            for (o, r) in reached.iter().enumerate() {
                if !r {
                    let k = ((o as f32) * (a as f32 - 1.0) / (b as f32 - 1.0).max(1.0)).round() as usize;
                    v.push((ins[k.min(a - 1)], outs[o]));
                }
            }
        }
        v
    }

    /// A connector's path through the junction.
    #[allow(clippy::too_many_arguments)]
    fn make_connector(&self, jid: JunctionId, from: LaneId, to: LaneId, mv: Movement, centre: Vec3, kind: JunctionKind, ring_r: f32) -> Connector {
        let (la, lb) = (self.lane(from).unwrap(), self.lane(to).unwrap());
        let (p0, t0) = geom::at(&la.points, la.length);
        let (p3, t3) = geom::at(&lb.points, 0.0);
        let mut pts = if kind == JunctionKind::Roundabout && mv != Movement::Straight || kind == JunctionKind::Roundabout && xz(p3 - p0).length() > ring_r * 1.2 {
            self.ring_path(p0, p3, centre, ring_r)
        } else if let Some(round) = (mv == Movement::UTurn && kind == JunctionKind::DeadEnd).then(|| self.round_the_end(jid, (p0, t0), p3, la.index as f32 * la.width)).flatten() {
            round
        } else if mv == Movement::UTurn {
            let sep = xz(p3 - p0).length();
            let k = sep * 0.9 + 3.0;
            let p1 = p0 + Vec3::new(t0.x, 0.0, t0.y) * k;
            let p2 = p3 - Vec3::new(t3.x, 0.0, t3.y) * k;
            (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
                })
                .collect()
        } else {
            self.turn_on_paving(jid, (p0, t0), (p3, t3), la.width.min(lb.width))
        };
        if pts.len() < 2 {
            pts = vec![p0, p3];
        }
        let s = geom::cumulative(&pts);
        let length = *s.last().unwrap();
        let speed_limit = curve_speed(&pts).min(la.speed_limit.max(lb.speed_limit));
        Connector {
            id: ConnectorId { junction: jid.0, idx: 0 },
            from,
            from_s: la.length,
            from_back_m: 0.0,
            to,
            to_s: 0.0,
            movement: mv,
            points: pts,
            s,
            length,
            speed_limit,
            control: Control::None,
            priority: 0,
            conflicts: vec![],
            signal: None,
            crossings: vec![],
            grade_separated: false,
            ramp_point: None,
        }
    }

    /// The turning place at a dead end: its middle, the way out to it and its radius.
    fn turning_place(&self, jid: JunctionId) -> Option<(Vec2, Vec2, f32)> {
        let j = self.junction(jid)?;
        let leg = j.legs.first()?;
        let r = self.road(leg.road)?;
        let (left, right) = r.profile.kerbs(self.config.left_hand);
        // the flare and the circle make up what the lanes stop short of
        let radius = crate::architect::ends::head_radius(r.ease[usize::from(leg.at_b)], (right - left) * 0.5)?;
        let len = geom::length(&r.centre);
        let (c, t) = geom::at(&r.centre, if leg.at_b { len - radius } else { radius });
        Some((xz(c), if leg.at_b { t } else { -t }, radius))
    }

    /// Round a turning place: out to its kerb on the near side, along it, and back into the lane out. The inner lanes of a
    /// wide road go round `inset` metres inside that.
    fn round_the_end(&self, jid: JunctionId, (p0, t0): (Vec3, Vec2), p3: Vec3, inset: f32) -> Option<Vec<Vec3>> {
        let (c, _, radius) = self.turning_place(jid)?;
        let side = right(t0) * right(t0).dot(xz(p0) - c).signum();
        let r = (radius - 2.4 - inset).max(2.5);
        let y = |k: f32| p0.y + (p3.y - p0.y) * k;
        let at = |a: f32| c + t0 * (r * a.cos()) + side * (r * a.sin());
        let first = 115f32.to_radians();
        let round = (0..=14).map(|i| { let k = i as f32 / 14.0; let q = at(first * (1.0 - 2.0 * k)); Vec3::new(q.x, y(k), q.y) });
        let (a, b) = (round.clone().next()?, round.clone().last()?);
        let tan = |s: f32| t0 * (first.sin() * s) + side * (-first.cos());
        let (into, back) = (geom::bezier(p0, t0, a, tan(1.0).normalize_or(t0), 6), geom::bezier(b, (t0 * -first.sin() + side * -first.cos()).normalize_or(-t0), p3, -t0, 6));
        Some(into.into_iter().chain(round.skip(1)).chain(back.into_iter().skip(1)).collect())
    }

    /// The way from one lane to another inside the paving. A smooth curve from stop line to stop line cuts across the
    /// pavement where those lie far back from the corner, as they do where streets meet at a slant.
    fn turn_on_paving(&self, jid: JunctionId, a: (Vec3, Vec2), b: (Vec3, Vec2), lane_w: f32) -> Vec<Vec3> {
        let smooth = geom::turn_path(a.0, a.1, b.0, b.1);
        let half = Vec2::new(2.3, (lane_w * 0.5 - 0.3).clamp(0.6, 1.0));
        let mut best = (self.off_paving(jid, &smooth, half), smooth);
        for radius in [18.0, 14.0, 11.0, 8.5, 7.0, 5.5] {
            if best.0 < 0.1 {
                break;
            }
            if let Some(p) = geom::corner_path(a.0, a.1, b.0, b.1, radius) {
                let off = self.off_paving(jid, &p, half);
                if off < best.0 - 0.05 {
                    best = (off, p);
                }
            }
        }
        best.1
    }

    /// How far a car of these half sizes reaches over the kerbs of the roads at a junction on its way along `path`, m.
    pub fn off_paving(&self, jid: JunctionId, path: &[Vec3], half: Vec2) -> f32 {
        let lh = self.config.left_hand;
        let Some(j) = self.junction(jid) else { return 0.0 };
        let roads: Vec<(&Road, f32, f32)> = j.legs.iter().filter_map(|l| self.road(l.road)).map(|r| (r, r.profile.kerbs(lh))).map(|(r, k)| (r, k.0, k.1)).collect();
        let ret = crate::architect::junctions::RETURN_RADIUS;
        // (how far a point lies outside the road that covers it best)
        let out = |q: Vec2| {
            let mut near = [f32::MAX; 2];
            for (r, left, rt) in &roads {
                let (d, s, p) = geom::project(&r.centre, q);
                let across = (q - xz(p)).dot(right(geom::at(&r.centre, s).1));
                let o = if s < 0.01 || s > r.length - 0.01 { d - (rt - left) * 0.5 } else { (left - across).max(across - rt) };
                if o < near[0] {
                    near = [o, near[0]];
                } else {
                    near[1] = near[1].min(o);
                }
            }
            // the round corner between two kerbs is paved as well
            if near[0] > 0.0 && near[1] < ret {
                let c = Vec2::new(ret - near[0], ret - near[1]);
                return near[0].min((ret - c.length()).max(0.0));
            }
            near[0]
        };
        let mut worst = 0.0f32;
        for w in path.windows(2) {
            let (a, b) = (xz(w[0]), xz(w[1]));
            let len = a.distance(b);
            if len < 0.01 {
                continue;
            }
            let f = (b - a) / len;
            for k in 0..(len / 1.5).ceil() as usize {
                let p = a + f * (k as f32 * 1.5).min(len);
                for (x, y) in [(0.6, 1.0), (0.6, -1.0), (-0.6, 1.0), (-0.6, -1.0)] {
                    worst = worst.max(out(p + f * half.x * x + right(f) * half.y * y));
                }
            }
        }
        worst
    }

    /// Round a roundabout's island, keeping it on the driver's inside.
    fn ring_path(&self, p0: Vec3, p3: Vec3, c: Vec3, r: f32) -> Vec<Vec3> {
        let lh = self.config.left_hand;
        let a0 = (p0.z - c.z).atan2(p0.x - c.x);
        let a1 = (p3.z - c.z).atan2(p3.x - c.x);
        // right-hand traffic circulates with the angle decreasing (see geom::right)
        let mut sweep = if lh { a1 - a0 } else { a0 - a1 };
        while sweep <= 0.2 {
            sweep += std::f32::consts::TAU;
        }
        let steps = ((sweep / 15f32.to_radians()).ceil() as usize).max(3);
        let mut pts = vec![p0];
        for i in 1..steps {
            let t = i as f32 / steps as f32;
            let a = if lh { a0 + sweep * t } else { a0 - sweep * t };
            let y = p0.y + (p3.y - p0.y) * t;
            pts.push(Vec3::new(c.x + a.cos() * r, y, c.z + a.sin() * r));
        }
        pts.push(p3);
        pts
    }

    /// An on-ramp (into `to` through an acceleration lane) or an off-ramp (out of `from` from a deceleration
    /// lane), beside the kerb lane of the motorway.
    fn ramp(&self, jid: JunctionId, from: LaneId, to: LaneId, on: bool, run: f32) -> Connector {
        let lh = self.config.left_hand;
        let (la, lb) = (self.lane(from).unwrap(), self.lane(to).unwrap());
        let out_side = if lh { -1.0 } else { 1.0 }; // the kerb side of the motorway lane
        let mut pts: Vec<Vec3>;
        let (from_s, to_s, rp);
        if on {
            let to_s0 = run.min(lb.length * 0.6);
            let taper = (to_s0 * 0.3).max(10.0).min(to_s0 * 0.5);
            let side = geom::offset(&lb.points, out_side * lb.width);
            let beside_start = (to_s0 * 0.12).min(20.0);
            let (p0, t0) = geom::at(&la.points, la.length);
            let (q1, tq1) = geom::at(&side, beside_start);
            pts = geom::bezier(p0, t0, q1, tq1, 8);
            let parallel = geom::slice(&side, beside_start, to_s0 - taper);
            pts.extend(parallel.into_iter().skip(1));
            let (pm, tm) = geom::at(&lb.points, to_s0);
            let last = *pts.last().unwrap();
            let lt = xz(last - pts[pts.len() - 2]).normalize_or(tm);
            pts.extend(geom::bezier(last, lt, pm, tm, 5).into_iter().skip(1));
            from_s = la.length;
            to_s = to_s0;
            rp = pm;
        } else {
            let back = run.min(la.length * 0.6);
            let fs = la.length - back;
            let taper = (back * 0.3).max(10.0).min(back * 0.5);
            let side = geom::offset(&la.points, out_side * la.width);
            let (pd, td) = geom::at(&la.points, fs);
            let (q1, tq1) = geom::at(&side, fs + taper);
            pts = geom::bezier(pd, td, q1, tq1, 5);
            let parallel = geom::slice(&side, fs + taper, la.length);
            pts.extend(parallel.into_iter().skip(1));
            let (p3, t3) = geom::at(&lb.points, 0.0);
            let last = *pts.last().unwrap();
            let lt = xz(last - pts[pts.len() - 2]).normalize_or(t3);
            pts.extend(geom::bezier(last, lt, p3, t3, 8).into_iter().skip(1));
            from_s = fs;
            to_s = 0.0;
            rp = pd;
        }
        let s = geom::cumulative(&pts);
        let length = *s.last().unwrap();
        Connector {
            id: ConnectorId { junction: jid.0, idx: 0 },
            from,
            from_s,
            from_back_m: la.length - from_s,
            to,
            to_s,
            movement: if on { Movement::Merge } else { Movement::Diverge },
            points: pts,
            s,
            length,
            speed_limit: (la.speed_limit.min(lb.speed_limit)).max(15.0).min(lb.speed_limit),
            control: Control::None,
            priority: 0,
            conflicts: vec![],
            signal: None,
            crossings: vec![],
            grade_separated: true,
            ramp_point: Some(rp),
        }
    }
}

/// The speed a path allows: lateral acceleration 2.5 m/s^2 on its tightest curve (over three points).
pub fn curve_speed(p: &[Vec3]) -> f32 {
    let mut rmin = f32::MAX;
    for w in p.windows(3) {
        let (a, b, c) = (xz(w[0]), xz(w[1]), xz(w[2]));
        let ab = a.distance(b);
        let bc = b.distance(c);
        let ca = c.distance(a);
        let area2 = (b - a).perp_dot(c - a).abs();
        if area2 < 1e-4 || ab < 0.05 || bc < 0.05 {
            continue;
        }
        rmin = rmin.min(ab * bc * ca / (2.0 * area2));
    }
    if rmin == f32::MAX { 40.0 } else { (2.5 * rmin).sqrt().clamp(3.0, 40.0) }
}
