//! Which cars touch each other, or somebody on foot, measured by the outlines they are drawn with: a check on the
//! driving rules that knows nothing of lanes, turns or right of way.

use super::*;

/// How far the outlines must reach into each other to count, m: bodies are round at the corners.
const SKIN: f32 = 0.08;

/// Two that touch.
#[derive(Clone, Debug)]
pub struct Touch {
    pub a: CarId,
    /// the other car, or the obstacle's id
    pub b: u32,
    /// "person", "vehicle" or, between traffic cars, where they were: "same lane", "neighbouring lanes", "junction",
    /// "bay" (one of them parked or on its way in or out of a space)
    pub kind: &'static str,
    /// how far one reaches into the other, m
    pub depth: f32,
    pub at: Vec2,
}

/// A box on the ground: middle, direction of its length, half length, half width.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub pos: Vec2,
    pub dir: Vec2,
    pub half: Vec2,
}

impl Outline {
    pub fn of(c: &Car) -> Option<Outline> {
        Some(Outline { pos: c.pos?, dir: c.heading.normalize_or(Vec2::X), half: Vec2::new(c.len, c.width) * 0.5 })
    }

    /// How deep two outlines reach into each other, m (nothing: they do not).
    pub fn depth(&self, o: &Outline) -> Option<f32> {
        let d = o.pos - self.pos;
        let mut least = f32::MAX;
        for ax in [self.dir, self.dir.perp(), o.dir, o.dir.perp()] {
            let half = |b: &Outline| b.half.x * b.dir.dot(ax).abs() + b.half.y * b.dir.perp().dot(ax).abs();
            let over = half(self) + half(o) - d.dot(ax).abs();
            if over <= 0.0 {
                return None;
            }
            least = least.min(over);
        }
        Some(least)
    }
}

impl TrafficSim {
    /// Everything that touches a car now.
    pub fn touching(&self) -> Vec<Touch> {
        const CELL: f32 = 12.0;
        let cell = |p: Vec2| ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let outlines: Vec<Option<Outline>> = self.cars.iter().map(|c| if c.remove { None } else { Outline::of(c) }).collect();
        for (i, o) in outlines.iter().enumerate() {
            if let Some(o) = o {
                grid.entry(cell(o.pos)).or_default().push(i);
            }
        }
        let near = |p: Vec2| {
            let (x, y) = cell(p);
            (-1..=1).flat_map(move |i| (-1..=1).map(move |j| (x + i, y + j))).filter_map(|k| grid.get(&k)).flatten().copied()
        };
        let mut out = vec![];
        for (i, a) in outlines.iter().enumerate() {
            let Some(a) = a else { continue };
            for j in near(a.pos).filter(|j| *j > i) {
                let Some(depth) = outlines[j].and_then(|b| a.depth(&b)).filter(|d| *d > SKIN) else { continue };
                let (ca, cb) = (&self.cars[i], &self.cars[j]);
                let bay = |c: &Car| matches!(c.state, CarState::Parked { .. } | CarState::Parking | CarState::Leaving);
                let kind = match (ca.seg, cb.seg) {
                    _ if bay(ca) || bay(cb) => "bay",
                    (x, y) if x == y => "same lane",
                    (Seg::Lane(_), Seg::Lane(_)) => "neighbouring lanes",
                    _ => "junction",
                };
                out.push(Touch { a: ca.id, b: cb.id, kind, depth, at: a.pos });
            }
        }
        for ob in &self.obstacles {
            let o = Outline { pos: ob.pos, dir: ob.heading.normalize_or(Vec2::X), half: Vec2::new(ob.half_len, ob.half_width) };
            for i in near(ob.pos) {
                if let Some(depth) = outlines[i].and_then(|a| a.depth(&o)).filter(|d| *d > SKIN) {
                    out.push(Touch { a: self.cars[i].id, b: ob.id, kind: if ob.kind == ObstacleKind::Pedestrian { "person" } else { "vehicle" }, depth, at: ob.pos });
                }
            }
        }
        out
    }
}
