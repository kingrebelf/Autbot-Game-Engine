//! Where every train of a line is at a time.
//!
//! All trains do the same round: from the first stop to the last and back, so many seconds behind each other. A round is
//! a list of stretches with even acceleration, so a train's place follows from the clock alone.

use super::{Rail, HALF, PLATFORM, TRACK};

/// Seconds a train stands at a stop, and at the ends of the line.
const DWELL: f64 = 45.0;
const TURN: f64 = 130.0;
/// Trains follow each other at least this many seconds apart: the one before has left the last platform by then.
pub const HEADWAY: f64 = 270.0;

#[derive(Clone, Copy, Debug)]
struct Stretch {
    t0: f64,
    dur: f64,
    s0: f64,
    v0: f64,
    a: f64,
    /// 1 out, -1 back
    dir: f64,
    stop: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Timetable {
    round: Vec<Stretch>,
    pub cycle: f64,
    pub trains: usize,
    ends: [f64; 2],
    left: bool,
}

/// A train at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    /// middle of the train along the line, metres
    pub s: f64,
    /// metres a second along the line, negative on the way back
    pub v: f64,
    pub a: f64,
    /// 1 on the way out, -1 on the way back
    pub dir: f64,
    /// the stop it stands at
    pub at: Option<usize>,
    /// seconds until it leaves (at a stop), or until it stands
    pub left_s: f64,
}

impl Timetable {
    pub fn new(r: &Rail, steam: bool) -> Timetable {
        let v = r.speed_kmh as f64 / 3.6;
        let (up, down) = if steam { (0.28, 0.45) } else { (0.55, 0.6) };
        let stops: Vec<f64> = r.stops.iter().map(|s| s.s as f64).collect();
        let mut t = Timetable { ends: [stops.first().copied().unwrap_or(0.0), stops.last().copied().unwrap_or(0.0)], left: r.left, ..Default::default() };
        let mut now = 0.0;
        let n = stops.len();
        if n < 2 {
            return t;
        }
        let mut add = |dur: f64, s0: f64, v0: f64, a: f64, dir: f64, stop: Option<usize>| {
            t.round.push(Stretch { t0: now, dur, s0, v0, a, dir, stop });
            now += dur;
        };
        for (dir, order) in [(1.0, (0..n).collect::<Vec<_>>()), (-1.0, (0..n).rev().collect())] {
            for w in order.windows(2) {
                let (a, b) = (stops[w[0]], stops[w[1]]);
                let len = (b - a).abs();
                // as fast as the line allows, or as the distance does
                let top = v.min((2.0 * len * up * down / (up + down)).sqrt());
                let (la, lb) = (top * top / (2.0 * up), top * top / (2.0 * down));
                let at_end = w[0] == 0 && dir > 0.0 || w[0] == n - 1 && dir < 0.0;
                add(if at_end { TURN } else { DWELL }, a, 0.0, 0.0, dir, Some(w[0]));
                add(top / up, a, 0.0, up, dir, None);
                add((len - la - lb).max(0.0) / top, a + dir * la, top, 0.0, dir, None);
                add(top / down, b - dir * lb, top, -down, dir, None);
            }
        }
        t.cycle = now;
        t.trains = r.trains.clamp(1, ((now / HEADWAY) as usize).max(1));
        t
    }

    /// Train `k` at a time of the line's clock, seconds.
    pub fn now(&self, k: usize, time: f64) -> Now {
        let t = (time + self.cycle * k as f64 / self.trains.max(1) as f64).rem_euclid(self.cycle.max(1.0));
        let i = self.round.partition_point(|r| r.t0 <= t).max(1) - 1;
        let Some(r) = self.round.get(i) else { return Now { s: 0.0, v: 0.0, a: 0.0, dir: 1.0, at: None, left_s: 0.0 } };
        let d = (t - r.t0).min(r.dur);
        let stands = (i..self.round.len()).chain(0..i).map(|j| &self.round[j]).take_while(|q| q.stop.is_none()).map(|q| q.dur).sum::<f64>();
        Now { s: r.s0 + r.dir * (r.v0 * d + 0.5 * r.a * d * d), v: r.dir * (r.v0 + r.a * d), a: r.a, dir: r.dir, at: r.stop, left_s: if r.stop.is_some() { r.dur - d } else { stands - d } }
    }

    /// Which side of the line's middle a train is on at `s`, metres to the right: its own track, except at the ends of
    /// the line, where it leaves the platform it came in at over the crossover.
    pub fn side(&self, s: f64, dir: f64) -> f32 {
        let own = if self.left { -dir } else { dir } as f32 * TRACK;
        // distance from the stop where it turned
        let d = (if dir > 0.0 { s - self.ends[0] } else { self.ends[1] - s }) as f32;
        let k = ((d - CROSS[0]) / (CROSS[1] - CROSS[0])).clamp(0.0, 1.0);
        own * (2.0 * ease(k) - 1.0)
    }
}

/// Where a crossover begins and ends, from the middle of the station.
pub const CROSS: [f32; 2] = [PLATFORM + 10.0, HALF - 10.0];

/// How a crossover swings from one track to the other: a bend, and back.
pub fn ease(k: f32) -> f32 {
    k * k * (3.0 - 2.0 * k)
}
