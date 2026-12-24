//! Lane changes (MOBIL: Kesting, Treiber and Helbing 2007) on multi-lane roads, for the route and for
//! overtaking, and overtaking in the opposing lane on two-lane roads where the centre line allows it (or round a
//! stopped obstacle) when the opposing lane is clear.

use super::driver::{self};
use super::idm;
use super::*;

pub enum Action {
    Change(LaneId),
    Overtake { passing: CarId, shift: f32 },
}

/// The car ahead of and behind position `s` in a lane (by bumper gaps), ignoring car `me`.
fn around(sim: &TrafficSim, lane: LaneId, s: f32, me: usize) -> (Option<(usize, f32)>, Option<(usize, f32)>) {
    let mut lead: Option<(usize, f32)> = None;
    let mut fol: Option<(usize, f32)> = None;
    let my_len = sim.cars[me].len;
    if let Some(list) = sim.occ.get(&Seg::Lane(lane)) {
        for o in list {
            if o.idx == me || o.reverse {
                continue;
            }
            let oc = &sim.cars[o.idx];
            let gap = (o.s - s).abs() - (my_len + oc.len) * 0.5;
            if o.s >= s {
                if lead.is_none_or(|l| gap < l.1) {
                    lead = Some((o.idx, gap));
                }
            } else if fol.is_none_or(|f| gap < f.1) {
                fol = Some((o.idx, gap));
            }
        }
    }
    (lead, fol)
}

/// The car nearest behind position `s` of a lane that is still on a connector into it.
fn turning_in(sim: &TrafficSim, net: &RoadNetwork, lane: &crate::roadnet::Lane, s: f32, my_len: f32) -> Option<(usize, f32)> {
    let cars = lane.predecessors.iter().filter_map(|k| Some((net.connector(*k)?.length, sim.occ.get(&Seg::Conn(*k))?)));
    cars.flat_map(|(len, list)| list.iter().map(move |o| (o.idx, s + len - o.s - (my_len + sim.cars[o.idx].len) * 0.5))).min_by(|a, b| a.1.total_cmp(&b.1))
}

fn acc(sim: &TrafficSim, i: usize, lead: Option<(usize, f32)>) -> f32 {
    let c = &sim.cars[i];
    let v0 = c.v0.max(2.0);
    match lead {
        Some((l, gap)) => idm::accel(&c.p.idm, c.v, v0, gap, c.v - sim.cars[l].v),
        None => idm::free(&c.p.idm, c.v, v0),
    }
}

fn acc_behind(sim: &TrafficSim, f: usize, gap: f32, leader_v: f32) -> f32 {
    let c = &sim.cars[f];
    idm::accel(&c.p.idm, c.v, c.v0.max(2.0), gap, c.v - leader_v)
}

/// Should car `i` change lane (MOBIL) or start overtaking now?
pub fn consider(sim: &TrafficSim, net: &RoadNetwork, i: usize) -> Option<Action> {
    let c = &sim.cars[i];
    let Seg::Lane(l) = c.seg else { return None };
    if c.committed.is_some() || c.yield_to.is_some() || c.overtake.is_some() || c.lc_cooldown > 0.0 || (c.lat - c.lat_target).abs() > 0.3 || !matches!(c.state, CarState::Driving) {
        return None;
    }
    let lane = net.lane(l)?;
    let mut dist_exit = lane.length - c.s;
    let mut required = c.plan.front().map(|r| driver::lanes_for(net, l, *r)).unwrap_or_default();
    // (a bus has to be in the lane beside its stop, and stays there however long the queue)
    if c.bus.is_some() && c.plan.is_empty() && c.dest_lane() == Some(l) {
        return None;
    }
    if let Some((kerb, left)) = bus::wrong_lane(net, c) {
        required = vec![kerb];
        dist_exit = dist_exit.min(left + 5.0);
    }
    let mandatory = !required.is_empty() && !required.contains(&l);
    if dist_exit < if mandatory { 4.0 } else { 20.0 } || c.s < 3.0 {
        return None;
    }
    let (lead_now, fol_now) = around(sim, l, c.s, i);
    let a_me = acc(sim, i, lead_now);
    // MOBIL over the neighbours in the same direction
    let mut best: Option<(f32, LaneId)> = None;
    let (steps, dir) = driver::lane_steps(net, l, &required);
    for (cand, side) in [(lane.left, 1), (lane.right, -1)] {
        let Some(b) = cand else { continue };
        let Some(bl) = net.lane(b) else { continue };
        if net.lane_closed(b, sim.t, c.emergency) {
            continue;
        }
        let s2 = c.s * bl.length / lane.length.max(0.1);
        let (lead_b, mut fol_b) = around(sim, b, s2, i);
        if fol_b.is_none() && s2 < 40.0 {
            fol_b = turning_in(sim, net, bl, s2, c.len);
        }
        // room for the car behind to see it and slow down (cars far from the player think only twice a second)
        let room = |f: usize| 1.0 + sim.cars[f].v * 0.6 + (sim.cars[f].v - c.v).max(0.0) * 0.8;
        if lead_b.is_some_and(|x| x.1 < 1.0) || fol_b.is_some_and(|x| x.1 < room(x.0)) {
            continue;
        }
        let b_safe = if mandatory && dist_exit < 60.0 { 4.5 } else { 3.0 };
        let a_me2 = acc(sim, i, lead_b);
        if a_me2 < -b_safe {
            continue;
        }
        let mut gain_others = 0.0;
        if let Some((f, gap)) = fol_b {
            let a_f2 = acc_behind(sim, f, gap, c.v);
            if a_f2 < -b_safe {
                continue;
            }
            let a_f = match lead_b {
                Some((ld, g2)) => acc_behind(sim, f, gap + g2 + c.len, sim.cars[ld].v),
                None => idm::free(&sim.cars[f].p.idm, sim.cars[f].v, sim.cars[f].v0.max(2.0)),
            };
            gain_others += a_f2 - a_f;
        }
        if let Some((o, gap)) = fol_now {
            let a_o = acc_behind(sim, o, gap, c.v);
            let a_o2 = match lead_now {
                Some((ld, g2)) => acc_behind(sim, o, gap + g2 + c.len, sim.cars[ld].v),
                None => idm::free(&sim.cars[o].p.idm, sim.cars[o].v, sim.cars[o].v0.max(2.0)),
            };
            gain_others += a_o2 - a_o;
        }
        // route: towards the lanes that make the next turn, away from them only far from the junction
        let bias = if required.is_empty() {
            0.0
        } else if mandatory {
            if side == dir && steps > 0 { 0.6 + 150.0 / dist_exit.max(5.0) } else { -2.0 }
        } else if required.contains(&b) {
            0.0
        } else {
            -(0.3 + 120.0 / dist_exit.max(5.0))
        };
        // a slight pull towards the kerb lanes (keep the fast lane free)
        let kerb = if side < 0 { 0.08 } else { -0.02 };
        let incentive = a_me2 - a_me + c.p.politeness * gain_others + bias + kerb;
        if incentive > c.p.lc_threshold && best.is_none_or(|bb| incentive > bb.0) {
            best = Some((incentive, b));
        }
    }
    if let Some((_, b)) = best {
        return Some(Action::Change(b));
    }
    // overtaking in the opposing lane on a two-lane road
    if lane.left.is_none() && lane.right.is_none() {
        if let (Some(opp), Some((li, gap))) = (lane.opposing, lead_now) {
            return overtake(sim, net, i, lane, opp, li, gap);
        }
    }
    None
}

fn overtake(sim: &TrafficSim, net: &RoadNetwork, i: usize, lane: &Lane, opp: LaneId, li: usize, gap: f32) -> Option<Action> {
    let c = &sim.cars[i];
    let ld = &sim.cars[li];
    let stopped_obstacle = matches!(ld.state, CarState::Crashed { .. } | CarState::AtStop { .. }) && ld.v < 0.5;
    // (in town nobody overtakes a car that moves: side streets and queues leave no way back in)
    let town = lane.speed_limit < 60.0 / 3.6 && lane.length < 600.0;
    // (a slow driver, not one who has just come round the corner and is picking up speed)
    let theirs = ld.v0.max(driver::desired_speed(sim, net, li));
    let slow = !town && theirs < 0.85 * c.v0 && ld.v < 0.85 * c.v0 && ld.hold_at.is_none() && ld.gap > 40.0;
    if !(stopped_obstacle || (slow && lane.overtaking && c.p.overtakes)) || gap > 35.0 || c.emergency && !stopped_obstacle && !slow {
        return None;
    }
    let ol = net.lane(opp)?;
    let shift = (ol.offset - lane.offset) * if lane.dir == Dir::Forward { 1.0 } else { -1.0 };
    let v_pass = if stopped_obstacle { 6.0f32.max(c.v) } else { c.v0 * driver::PASSING };
    // (what it can really do: hardly faster than the other car, it would meet the oncoming traffic still alongside)
    let rel = v_pass - ld.v;
    if rel < 1.5 {
        return None;
    }
    let d_rel = gap + ld.len + c.len + 10.0;
    let t_pass = d_rel / rel;
    let d_pass = t_pass * (ld.v + rel);
    let remaining = lane.length - c.s;
    if remaining < d_pass + 25.0 {
        return None;
    }
    // and there must be a place to go back to: not a queue that has closed up by then
    if !stopped_obstacle && (ld.v < 2.0 || ld.gap < d_pass + 15.0) {
        return None;
    }
    // (nor round a bus into the back of the queue ahead of it)
    let front = ld.s + ld.len * 0.5;
    if ld.bus.is_some() && sim.occ.get(&ld.seg).is_some_and(|l| l.iter().any(|o| o.idx != li && !o.reverse && o.s > ld.s && o.s < front + c.len + 18.0)) {
        return None;
    }
    // the opposing lane must be clear for the whole manoeuvre
    let (dist_onc, v_onc) = oncoming(sim, net, c, lane, opp);
    let v_onc = v_onc.max(ol.speed_limit * 0.9);
    if dist_onc < t_pass * (v_pass + v_onc) + 40.0 {
        return None;
    }
    // cars entering the opposing lane from the far junction in the meantime
    if remaining < d_pass + ol.speed_limit * t_pass + 20.0 {
        return None;
    }
    Some(Action::Overtake { passing: ld.id, shift })
}

/// Nearest car coming the other way in the opposing lane ahead of car `c`: (distance, its speed).
pub fn oncoming(sim: &TrafficSim, net: &RoadNetwork, c: &Car, lane: &Lane, opp: LaneId) -> (f32, f32) {
    let Some(ol) = net.lane(opp) else { return (f32::INFINITY, 0.0) };
    let s_o = ol.length - c.s * ol.length / lane.length.max(0.1);
    let mut best = (f32::INFINITY, 0.0);
    if let Some(list) = sim.occ.get(&Seg::Lane(opp)) {
        for o in list {
            if o.reverse || o.idx >= sim.cars.len() || sim.cars[o.idx].id == c.id {
                continue;
            }
            if o.s < s_o + 2.0 {
                let d = s_o - o.s;
                if d < best.0 {
                    best = (d.max(0.0), sim.cars[o.idx].v);
                }
            }
        }
    }
    best
}
