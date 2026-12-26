//! How much room two ways through a junction leave each other: by the outlines of the cars on them, not by where the
//! two lines cross. Two turns whose lines never meet may still be too narrow for two cars side by side.

use super::touch::Outline;
use super::*;
use std::sync::{Arc, Mutex};

/// An ordinary car, m.
const LEN: f32 = 4.7;
const WIDTH: f32 = 1.86;
/// Ways that only graze each other's outline by this much are used at the same time, m.
const GRAZE: f32 = 0.15;

/// The other ways through its junction that a way comes too near to.
#[derive(Default, Debug)]
pub struct Room {
    /// from another lane: how far along itself the rear of a car there must have come before this way is free
    pub across: Vec<(ConnectorId, f32)>,
    /// from the same lane: the same, and how much further along the lane it leaves than this one
    pub beside: Vec<(ConnectorId, f32, f32)>,
}

impl Room {
    pub fn clear(&self, other: ConnectorId) -> Option<f32> {
        self.across.iter().find(|x| x.0 == other).map(|x| x.1)
    }
}

/// Worked out when first asked for: a city has tens of thousands of ways, and a car sees a few.
#[derive(Default)]
pub struct Rooms(Mutex<HashMap<ConnectorId, Arc<Room>>>);

impl Clone for Rooms {
    fn clone(&self) -> Rooms {
        Rooms::default()
    }
}

impl Rooms {
    pub fn of(&self, net: &RoadNetwork, con: &Connector) -> Arc<Room> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(con.id).or_insert_with(|| Arc::new(measure(net, con))).clone()
    }

    pub fn forget(&mut self) {
        self.0.get_mut().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// A car every metre along a way, from the stop line until it has left the junction: where its middle is, and its outline.
fn cars_on(con: &Connector) -> Vec<(f32, Outline)> {
    let n = ((con.length + LEN) / 0.8).ceil() as usize;
    (0..=n)
        .map(|k| {
            let s = -LEN * 0.5 + (con.length + LEN) * k as f32 / n as f32;
            let (p, dir) = geom::at(&con.points, s.clamp(0.0, con.length));
            let past = s - s.clamp(0.0, con.length);
            (s, Outline { pos: geom::xz(p) + dir * past, dir, half: Vec2::new(LEN, WIDTH) * 0.5 })
        })
        .collect()
}

fn measure(net: &RoadNetwork, con: &Connector) -> Room {
    let mut room = Room::default();
    let Some(j) = net.junction(JunctionId(con.id.junction)) else { return room };
    let mine = cars_on(con);
    let crosses = |o: ConnectorId| con.conflicts.iter().find(|c| c.other == o);
    for o in j.connectors.iter().filter(|o| o.id != con.id) {
        let same = o.from == con.from;
        let met = crosses(o.id);
        // (over a bridge; or into the same lane, where one follows the other)
        if met.is_some_and(|c| c.kind == ConflictKind::Merge) || o.to == con.to || o.grade_separated != con.grade_separated || (met.is_none() && !same && o.grade_separated) {
            continue;
        }
        let last = cars_on(o).into_iter().rev().find(|(_, b)| mine.iter().any(|(_, a)| a.pos.distance_squared(b.pos) < 26.0 && a.depth(b).is_some_and(|d| d > GRAZE)));
        let Some((s, _)) = last else { continue };
        let clear = (s - LEN * 0.5 + 0.8).min(o.length + junction::CLEAR - 0.2);
        if same {
            room.beside.push((o.id, clear, o.from_s - con.from_s));
        } else {
            room.across.push((o.id, clear));
        }
    }
    room
}
