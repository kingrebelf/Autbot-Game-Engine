//! Parking: parallel bays along the kerb of streets that have a parking strip, and lots with perpendicular or
//! angled bays along aisles. Every space has a pose, a size, the lane a car leaves to reach it and a path in.

use super::geom::{self, right, xz};
use super::*;

/// A rectangle bays must keep out of (a building in a lot): centre, axis angle (degrees, the x axis runs along
/// (cos a, -sin a)), half sizes.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Keepout {
    pub c: [f32; 2],
    pub angle_deg: f32,
    pub half: [f32; 2],
}

pub fn axis(angle_deg: f32) -> Vec2 {
    let (s, c) = angle_deg.to_radians().sin_cos();
    Vec2::new(c, -s)
}

/// A space along the kerb: room for the longest pickup, and for its neighbours to get out (22 to 24 ft in practice).
pub const BAY_PARALLEL: f32 = 7.0;
pub const BAY_W: f32 = 2.5;
pub const BAY_D: f32 = 5.0;

/// Lanes and spaces near an area, for keeping new bays clear of them.
struct Clearance<'a> {
    lanes: Vec<(&'a Lane, Vec2, Vec2)>,
    spaces: Vec<&'a ParkingSpace>,
}

impl<'a> Clearance<'a> {
    fn new(net: &'a RoadNetwork, c: Vec2, reach: f32, skip_road: Option<RoadId>, skip_lot: Option<u32>) -> Self {
        let mut lanes = vec![];
        for l in net.lanes_iter() {
            let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
            for p in &l.points {
                lo = lo.min(xz(*p));
                hi = hi.max(xz(*p));
            }
            let near = c.x > lo.x - reach && c.x < hi.x + reach && c.y > lo.y - reach && c.y < hi.y + reach;
            if near {
                lanes.push((l, lo, hi));
            }
        }
        let mut spaces: Vec<&ParkingSpace> = net.roads_iter().filter(|r| Some(r.id) != skip_road).flat_map(|r| r.parking.iter()).collect();
        spaces.extend(net.lots.iter().flatten().filter(|l| Some(l.id) != skip_lot).flat_map(|l| l.spaces.iter()));
        spaces.retain(|s| xz(s.pos).distance(c) < reach + 10.0);
        Clearance { lanes, spaces }
    }

    /// Is a bay (centre, heading, half length and width) clear of every lane and space here?
    fn clear(&self, p: Vec2, h: Vec2, half: Vec2, mine: &[ParkingSpace]) -> bool {
        let r = half.length() + 4.0;
        for (l, lo, hi) in &self.lanes {
            if p.x < lo.x - r || p.x > hi.x + r || p.y < lo.y - r || p.y > hi.y + r {
                continue;
            }
            for s in l.points.windows(2) {
                let (a, b) = (xz(s[0]), xz(s[1]));
                let len = a.distance(b);
                if len < 0.01 || geom::dist_seg(p, a, b) > r + l.width {
                    continue;
                }
                if geom::obb_overlap(p, h, half, (a + b) * 0.5, (b - a) / len, Vec2::new(len * 0.5, l.width * 0.5)) {
                    return false;
                }
            }
        }
        for s in self.spaces.iter().copied().chain(mine.iter()) {
            if xz(s.pos).distance(p) < r + s.length && geom::obb_overlap(p, h, half, xz(s.pos), s.heading, Vec2::new(s.length * 0.5, s.width * 0.5)) {
                return false;
            }
        }
        true
    }
}

/// A bay of a lot in the lot's own axes: along its aisles, and across them.
pub(crate) struct Bay {
    pub at: Vec2,
    pub aisle: usize,
    pub aisle_v: f32,
    /// on which side of the aisle, and the how manieth along it
    pub side: f32,
    pub k: i32,
}

impl Bay {
    /// A car parked nose in faces away from the aisle.
    fn heading(&self, ax: Vec2, angled: bool) -> Vec2 {
        let face = right(ax) * self.side;
        if angled { (face * 60f32.to_radians().sin() + ax * 60f32.to_radians().cos()).normalize() } else { face }
    }
}

fn lot_point(c: Vec3, ax: Vec2, u: f32, v: f32) -> Vec3 {
    let ac = right(ax);
    c + Vec3::new(ax.x * u + ac.x * v, 0.0, ax.y * u + ac.y * v)
}

/// Where the aisles of a lot run (across it, from its middle), and all bays along them. The architect paints its car
/// parks by this too, so that cars stand between the lines.
pub(crate) fn layout(size: Vec2, angled: bool) -> (Vec<f32>, Vec<Bay>) {
    let (w, d) = (size.x, size.y);
    let (bay_d, aisle_w, pitch) = if angled { (5.5, 4.5, BAY_W / 60f32.to_radians().sin()) } else { (BAY_D, 6.0, BAY_W) };
    // the strip a row of bays takes across the lot (an angled bay is a rotated rectangle)
    let strip = if angled { bay_d * 60f32.to_radians().sin() + BAY_W * 0.5 } else { bay_d };
    let module = strip * 2.0 + aisle_w;
    let n_mod = (d / module).floor() as usize;
    let single = n_mod == 0 && d >= strip + aisle_w;
    let used = if single { strip + aisle_w } else { n_mod as f32 * module };
    let (mut aisles, mut bays) = (vec![], vec![]);
    for m in 0..if single { 1 } else { n_mod } {
        let v0 = -used * 0.5 + m as f32 * module;
        let aisle_v = if single { v0 + aisle_w * 0.5 } else { v0 + strip + aisle_w * 0.5 };
        aisles.push(aisle_v);
        let mut u = -w * 0.5 + 1.0 + pitch * 0.5;
        let mut k = 0;
        while u + pitch * 0.5 <= w * 0.5 - 1.0 {
            for side in [-1.0f32, 1.0] {
                if !(single && side < 0.0) {
                    bays.push(Bay { at: Vec2::new(u, aisle_v + side * (aisle_w * 0.5 + strip * 0.5)), aisle: m, aisle_v, side, k });
                }
            }
            u += pitch;
            k += 1;
        }
    }
    (aisles, bays)
}

/// The lines of a lot with perpendicular bays, each once, for the bays whose middle is `open`.
pub(crate) fn bay_lines(centre: Vec2, size: Vec2, angle_deg: f32, open: &dyn Fn(Vec2) -> bool) -> Vec<[Vec2; 2]> {
    let (c, ax) = (Vec3::new(centre.x, 0.0, centre.y), axis(angle_deg));
    let at = |u: f32, v: f32| xz(lot_point(c, ax, u, v));
    let mut done = std::collections::HashSet::new();
    let mut lines = vec![];
    for b in layout(size, false).1.iter().filter(|b| open(at(b.at.x, b.at.y))) {
        for e in [0, 1] {
            if done.insert((b.aisle, b.side > 0.0, b.k + e)) {
                let u = b.at.x + BAY_W * (e as f32 - 0.5);
                lines.push([-1.0f32, 1.0].map(|s| at(u, b.at.y + s * (BAY_D * 0.5 - 0.1))));
            }
        }
    }
    lines
}

impl RoadNetwork {
    /// Parallel bays along the road's parking strips.
    pub fn kerb_parking(&mut self, rid: RoadId) {
        let lh = self.config.left_hand;
        let Some(r) = self.road(rid) else { return };
        let p = &r.profile;
        let mut spaces: Vec<ParkingSpace> = vec![];
        let mid_pt = xz(geom::at(&r.centre, r.length * 0.5).0);
        let clearance = Clearance::new(self, mid_pt, r.length * 0.5 + 20.0, Some(rid), None);
        if self.config.parking && r.since(PARKING_FROM) && p.vehicles && (p.parking_w[0] > 0.5 || p.parking_w[1] > 0.5) && !r.lanes.is_empty() {
            let len = r.length;
            let (el, er) = p.lane_edges(lh);
            let (s0, s1) = (r.trim[0] + 8.0, len - r.trim[1] - 8.0);
            let blocked = |s: f32| r.crossings.iter().any(|x| (x.s - s).abs() < 6.0 + BAY_PARALLEL * 0.5) || r.structures.iter().any(|sp| s > sp.s0 - 5.0 && s < sp.s1 + 5.0);
            for side in [0usize, 1] {
                let w = p.parking_w[side];
                if w < 0.5 {
                    continue;
                }
                let o = if side == 0 { el - w * 0.5 } else { er + w * 0.5 };
                // the lane beside the strip: the nearest lane by offset
                let lane = r.lanes.iter().min_by(|a, b| (a.offset - o).abs().total_cmp(&(b.offset - o).abs())).unwrap();
                let mut s = s0;
                while s + BAY_PARALLEL <= s1 {
                    let mid = s + BAY_PARALLEL * 0.5;
                    if blocked(mid) {
                        s += 1.0;
                        continue;
                    }
                    let (c, t) = geom::at(&r.centre, mid);
                    let rt = right(t);
                    let pos = c + Vec3::new(rt.x * o, 0.0, rt.y * o);
                    let (_, ls, _) = geom::project(&lane.points, xz(pos));
                    let (_, lt) = geom::at(&lane.points, ls);
                    let lane_s = (ls - 9.0).max(0.0);
                    let (lp, lpt) = geom::at(&lane.points, lane_s);
                    let entry = geom::bezier(lp, lpt, pos, lt, 8);
                    if !clearance.clear(xz(pos), lt, Vec2::new(BAY_PARALLEL * 0.5 - 0.1, w * 0.5 - 0.1), &spaces) {
                        s += 1.0;
                        continue;
                    }
                    spaces.push(ParkingSpace { id: SpaceId { owner: rid.0, idx: spaces.len() as u16, lot: false }, kind: SpaceKind::Parallel, pos, heading: lt, length: BAY_PARALLEL - 0.2, width: w - 0.2, lane: Some(lane.id), lane_s, entry });
                    s += BAY_PARALLEL;
                }
            }
        }
        self.roads[rid.0 as usize].as_mut().unwrap().parking = spaces;
    }

    /// Add a parking lot; returns its id.
    pub fn add_lot(&mut self, centre: Vec3, size: Vec2, angle_deg: f32, kind: SpaceKind, name: &str, keepout: Vec<Keepout>) -> u32 {
        let id = self.lots.len() as u32;
        self.lots.push(Some(Lot { id, centre, size, yaw_deg: angle_deg, kind, name: name.into(), keepout, spaces: vec![], aisles: vec![], entry: vec![], entry_lane: None, painted: false }));
        self.build_lot(id);
        id
    }

    pub fn remove_lot(&mut self, id: u32) -> bool {
        let ok = self.lots.get(id as usize).map(|l| l.is_some()).unwrap_or(false);
        if ok {
            self.lots[id as usize] = None;
            self.touched();
            self.occupancy.retain(|k, _| !(k.lot && k.owner == id));
        }
        ok
    }

    /// Lay out a lot's bays and aisles and join it to the nearest lane.
    pub fn build_lot(&mut self, id: u32) {
        self.touched();
        let Some(Some(lot)) = self.lots.get(id as usize) else { return };
        let ax = axis(lot.yaw_deg);
        let (w, d) = (lot.size.x, lot.size.y);
        let c = lot.centre;
        let angled = lot.kind == SpaceKind::Angled;
        let bay_d = if angled { 5.5 } else { BAY_D };
        let at = |u: f32, v: f32| lot_point(c, ax, u, v);
        let (aisles, bays) = layout(lot.size, angled);
        let aisles: Vec<Vec<Vec3>> = aisles.iter().map(|v| vec![at(-w * 0.5, *v), at(w * 0.5, *v)]).collect();
        // (position, heading, along the aisle, across the lot to it, aisle)
        let mut raw: Vec<(Vec3, Vec2, f32, f32, usize)> = bays.iter().map(|b| (at(b.at.x, b.at.y), b.heading(ax, angled), b.at.x, b.aisle_v, b.aisle)).collect();
        // keep out of buildings, lanes and other bays
        let keep = lot.keepout.clone();
        let half = Vec2::new(bay_d * 0.5, BAY_W * 0.5);
        let clearance = Clearance::new(self, xz(c), (w + d) * 0.5 + 10.0, None, Some(id));
        let clear = |pos: Vec3, h: Vec2| {
            let p2 = xz(pos);
            for k in &keep {
                let ka = axis(k.angle_deg);
                if geom::obb_overlap(p2, h, half, Vec2::from(k.c), ka, Vec2::from(k.half)) {
                    return false;
                }
            }
            clearance.clear(p2, h, half, &[])
        };
        raw.retain(|r| clear(r.0, r.1));
        // the entrance: the aisle end nearest a lane
        let mut best: Option<(f32, usize, bool, LaneId, f32)> = None;
        for (k, a) in aisles.iter().enumerate() {
            for (end, p) in [(false, a[0]), (true, a[1])] {
                if let Some((lid, s, dd)) = self.nearest_lane(xz(p), None)
                    && best.is_none_or(|b| dd < b.0) {
                        best = Some((dd, k, end, lid, s));
                    }
            }
        }
        let mut entry = vec![];
        let mut entry_lane = None;
        let mut spaces = vec![];
        if let Some((_, k, end, lid, s)) = best {
            let a = &aisles[k];
            let gate = if end { a[1] } else { a[0] };
            let into = if end { -ax } else { ax };
            let lane = self.lane(lid).unwrap();
            let s0 = (s - 6.0).max(0.0);
            let (lp, lt) = geom::at(&lane.points, s0);
            let mut gate_y = gate;
            gate_y.y = lp.y.max(gate.y);
            entry = geom::bezier(lp, lt, gate_y, into, 10);
            entry_lane = Some(lid);
            for (pos, heading, u, aisle_v, ai) in &raw {
                let front = at(*u, *aisle_v);
                let g = if end { aisles[*ai][1] } else { aisles[*ai][0] };
                let mut path = entry.clone();
                if *ai != k {
                    // along the end of the lot to the other aisle
                    path.push(g);
                }
                path.push(front);
                path.extend(geom::bezier(front, xz(front - path[path.len() - 2]).normalize_or(ax), *pos, *heading, 6).into_iter().skip(1));
                spaces.push(ParkingSpace { id: SpaceId { owner: id, idx: spaces.len() as u16, lot: true }, kind: if angled { SpaceKind::Angled } else { SpaceKind::Perpendicular }, pos: *pos, heading: *heading, length: bay_d - 0.2, width: BAY_W - 0.15, lane: Some(lid), lane_s: s0, entry: path });
            }
        }
        let lot = self.lots[id as usize].as_mut().unwrap();
        lot.spaces = spaces;
        lot.aisles = aisles;
        lot.entry = entry;
        lot.entry_lane = entry_lane;
    }
}
