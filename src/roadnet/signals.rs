//! Traffic signals: a controller per signalled junction with phases (protected and permissive turns,
//! pedestrian walks, an exclusive pedestrian phase where it is needed), yellow and all-red clearances,
//! fixed-time or a simple actuated mode, and offsets for green waves along corridors.

use super::geom;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalState {
    /// go, with right of way
    Green,
    /// go, but give way to conflicting traffic and people crossing (a permissive turn)
    Permissive,
    Yellow,
    Red,
    /// not signalled (or the signal is dark)
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkState {
    Walk,
    /// finish crossing, do not start
    FlashingDontWalk,
    DontWalk,
    Uncontrolled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SignalMode {
    #[default]
    Fixed,
    /// phases end early when nobody calls for them (vehicles call with `detector_call`)
    Actuated,
}

/// Timing chosen by hand (set_signal); kept through rebuilds and saved with the scene.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SignalConfig {
    pub mode: SignalMode,
    /// total cycle; greens are scaled to fit
    pub cycle_s: Option<f32>,
    /// green time of each phase in order
    pub greens: Option<Vec<f32>>,
    pub offset_s: f32,
    pub yellow_s: Option<f32>,
    pub all_red_s: Option<f32>,
    /// separate protected phases for left turns (right turns in left-hand traffic)
    pub protected_turns: Option<bool>,
    /// an exclusive phase when only people cross
    pub pedestrian_phase: Option<bool>,
    pub min_green_s: Option<f32>,
    pub max_green_s: Option<f32>,
    /// actuated: a phase ends when nobody has called for this long
    pub gap_s: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Phase {
    pub name: String,
    pub green_s: f32,
    /// (connector index in the junction, protected)
    pub movements: Vec<(u16, bool)>,
    /// crossings (index in the junction) that walk
    pub walk: Vec<u16>,
    /// shortest green (people need time to cross)
    pub min_green_s: f32,
    pub max_green_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Stage {
    #[default]
    Green,
    Yellow,
    AllRed,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct Runtime {
    phase: usize,
    stage: Stage,
    start: f64,
    /// last call per phase and when each phase was last served
    calls: Vec<f64>,
    served: Vec<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignalController {
    pub junction: JunctionId,
    pub mode: SignalMode,
    pub phases: Vec<Phase>,
    pub yellow_s: f32,
    pub all_red_s: f32,
    pub offset_s: f32,
    pub cycle_s: f32,
    pub gap_s: f32,
    /// clearance (flashing don't walk) per crossing index
    pub clearance: Vec<(u16, f32)>,
    rt: Runtime,
}

impl SignalController {
    fn block(&self, p: usize) -> f32 {
        self.phases[p].green_s + self.yellow_s + self.all_red_s
    }

    /// Phase and time into it under fixed timing.
    fn fixed_at(&self, t: f64) -> (usize, f32) {
        let tau = (t - self.offset_s as f64).rem_euclid(self.cycle_s.max(1.0) as f64) as f32;
        let mut acc = 0.0;
        for p in 0..self.phases.len() {
            let b = self.block(p);
            if tau < acc + b {
                return (p, tau - acc);
            }
            acc += b;
        }
        (self.phases.len().saturating_sub(1), 0.0)
    }

    fn in_phase(&self, p: usize, c: u16) -> Option<bool> {
        self.phases.get(p)?.movements.iter().find(|m| m.0 == c).map(|m| m.1)
    }

    /// What connector `c` (its index in the junction) sees at time t.
    pub fn state(&self, c: u16, t: f64) -> SignalState {
        if self.phases.is_empty() {
            return SignalState::Off;
        }
        let go = |prot: bool| if prot { SignalState::Green } else { SignalState::Permissive };
        let (p, stage, next) = match self.mode {
            SignalMode::Fixed => {
                let (p, u) = self.fixed_at(t);
                let g = self.phases[p].green_s;
                let st = if u < g { Stage::Green } else if u < g + self.yellow_s { Stage::Yellow } else { Stage::AllRed };
                (p, st, (p + 1) % self.phases.len())
            }
            SignalMode::Actuated => (self.rt.phase.min(self.phases.len() - 1), self.rt.stage, usize::MAX),
        };
        match (self.in_phase(p, c), stage) {
            (Some(prot), Stage::Green) => go(prot),
            (Some(prot), _) if next != usize::MAX && self.in_phase(next, c).is_some() => {
                // carries on into the next phase: no clearance
                let _ = prot;
                go(self.in_phase(next, c).unwrap())
            }
            (Some(_), Stage::Yellow) => SignalState::Yellow,
            _ => SignalState::Red,
        }
    }

    /// Pedestrian light of crossing `x` (index in the junction) at time t.
    pub fn walk(&self, x: u16, t: f64) -> WalkState {
        if self.phases.is_empty() {
            return WalkState::Uncontrolled;
        }
        let clear = self.clearance.iter().find(|c| c.0 == x).map(|c| c.1).unwrap_or(5.0);
        let (p, u) = match self.mode {
            SignalMode::Fixed => self.fixed_at(t),
            SignalMode::Actuated => {
                let u = (t - self.rt.start) as f32;
                (self.rt.phase.min(self.phases.len() - 1), if self.rt.stage == Stage::Green { u } else { f32::MAX })
            }
        };
        let ph = &self.phases[p];
        if !ph.walk.contains(&x) {
            return WalkState::DontWalk;
        }
        let g = if self.mode == SignalMode::Actuated { ph.max_green_s.max(ph.min_green_s) } else { ph.green_s };
        if u < (g - clear).max(ph.min_green_s.min(g) * 0.4) {
            WalkState::Walk
        } else if u < g {
            WalkState::FlashingDontWalk
        } else {
            WalkState::DontWalk
        }
    }

    /// A vehicle or a person asks for the phases that serve connector (or crossing) `c` (actuated mode).
    pub fn detector_call(&mut self, c: u16, pedestrian: bool, t: f64) {
        self.ensure_rt();
        for (k, p) in self.phases.iter().enumerate() {
            let hit = if pedestrian { p.walk.contains(&c) } else { p.movements.iter().any(|m| m.0 == c) };
            if hit {
                self.rt.calls[k] = t;
            }
        }
    }

    fn ensure_rt(&mut self) {
        let n = self.phases.len();
        if self.rt.calls.len() != n {
            self.rt.calls = vec![f64::MIN; n];
            self.rt.served = vec![f64::MIN; n];
        }
    }

    /// Advance an actuated controller to time t (fixed timing needs no updates).
    pub fn update(&mut self, t: f64) {
        if self.mode != SignalMode::Actuated || self.phases.is_empty() {
            return;
        }
        self.ensure_rt();
        let n = self.phases.len();
        if self.rt.start > t {
            self.rt.start = t;
        }
        loop {
            let el = (t - self.rt.start) as f32;
            let p = self.rt.phase.min(n - 1);
            match self.rt.stage {
                Stage::Green => {
                    let ph = &self.phases[p];
                    let waiting = (0..n).any(|q| q != p && self.rt.calls[q] > self.rt.served[q]);
                    let mine_quiet = (t - self.rt.calls[p]) as f32 > self.gap_s;
                    if el >= ph.min_green_s && waiting && (mine_quiet || el >= ph.max_green_s) {
                        self.rt.stage = Stage::Yellow;
                        self.rt.start += el.max(ph.min_green_s).min(if mine_quiet { el } else { ph.max_green_s }) as f64;
                        if self.rt.start > t {
                            self.rt.start = t;
                        }
                        continue;
                    }
                    return;
                }
                Stage::Yellow => {
                    if el >= self.yellow_s {
                        self.rt.stage = Stage::AllRed;
                        self.rt.start += self.yellow_s as f64;
                        continue;
                    }
                    return;
                }
                Stage::AllRed => {
                    if el >= self.all_red_s {
                        // the next phase with a call (round the cycle), else the next in order
                        let next = (1..=n).map(|k| (p + k) % n).find(|&q| self.rt.calls[q] > self.rt.served[q]).unwrap_or((p + 1) % n);
                        self.rt.start += self.all_red_s as f64;
                        self.rt.phase = next;
                        self.rt.stage = Stage::Green;
                        self.rt.served[next] = self.rt.start;
                        continue;
                    }
                    return;
                }
            }
        }
    }

    /// Phases in which two protected movements conflict, or a protected movement crosses a walking crossing
    /// (should be none): (phase, connector, connector or crossing).
    pub fn violations(&self, j: &Junction) -> Vec<String> {
        let mut v = vec![];
        for (k, ph) in self.phases.iter().enumerate() {
            for &(a, pa) in &ph.movements {
                let Some(ca) = j.connectors.get(a as usize) else { continue };
                for &(b, pb) in &ph.movements {
                    if b <= a || !(pa && pb) {
                        continue;
                    }
                    if ca.conflicts.iter().any(|c| c.other.idx == b) {
                        v.push(format!("phase {k} ({}): protected connectors {a} and {b} conflict", ph.name));
                    }
                }
                if pa {
                    for (x, _) in &ca.crossings {
                        if ph.walk.contains(&x.idx) {
                            v.push(format!("phase {k} ({}): protected connector {a} crosses walking crossing {}", ph.name, x.idx));
                        }
                    }
                }
            }
        }
        v
    }

    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode, "cycle_s": geom::r2(self.cycle_s), "offset_s": geom::r2(self.offset_s), "yellow_s": self.yellow_s, "all_red_s": self.all_red_s,
            "phases": self.phases.iter().map(|p| serde_json::json!({"name": p.name, "green_s": geom::r2(p.green_s),
                "protected": p.movements.iter().filter(|m| m.1).map(|m| m.0).collect::<Vec<_>>(),
                "permissive": p.movements.iter().filter(|m| !m.1).map(|m| m.0).collect::<Vec<_>>(), "walk": p.walk})).collect::<Vec<_>>(),
        })
    }
}

/// A mid-block pelican crossing's own lights: traffic green, yellow, then people walk.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CrossingSignal {
    pub offset_s: f64,
    pub vehicle_green_s: f32,
    pub yellow_s: f32,
    pub walk_s: f32,
    pub clearance_s: f32,
}

impl CrossingSignal {
    pub fn new(offset: f64, clearance: f32) -> Self {
        CrossingSignal { offset_s: offset, vehicle_green_s: 40.0, yellow_s: 3.0, walk_s: 7.0, clearance_s: clearance.clamp(3.0, 20.0) }
    }
    fn cycle(&self) -> f32 {
        self.vehicle_green_s + self.yellow_s + 1.0 + self.walk_s + self.clearance_s + 1.0
    }
    fn tau(&self, t: f64) -> f32 {
        (t - self.offset_s).rem_euclid(self.cycle() as f64) as f32
    }
    pub fn vehicle(&self, t: f64) -> SignalState {
        let u = self.tau(t);
        if u < self.vehicle_green_s {
            SignalState::Green
        } else if u < self.vehicle_green_s + self.yellow_s {
            SignalState::Yellow
        } else {
            SignalState::Red
        }
    }
    pub fn walk(&self, t: f64) -> WalkState {
        let u = self.tau(t) - (self.vehicle_green_s + self.yellow_s + 1.0);
        if u < 0.0 {
            WalkState::DontWalk
        } else if u < self.walk_s {
            WalkState::Walk
        } else if u < self.walk_s + self.clearance_s {
            WalkState::FlashingDontWalk
        } else {
            WalkState::DontWalk
        }
    }
}

/// Plan the controller of a signalled junction from its connectors, crossings and traffic.
pub fn plan(net: &RoadNetwork, jid: JunctionId, cfg: Option<&SignalConfig>) -> SignalController {
    let j = net.junction(jid).unwrap();
    let lh = net.config.left_hand;
    let near = if lh { Movement::Left } else { Movement::Right };
    let far = if lh { Movement::Right } else { Movement::Left };
    let def = SignalConfig::default();
    let cfg = cfg.unwrap_or(&def);
    // approaches and their connectors
    let leg_of = |l: LaneId| j.legs.iter().position(|g| g.road.0 == l.road && net.lane(l).map(|x| x.to_junction == jid).unwrap_or(false));
    let mut by_leg: Vec<Vec<u16>> = vec![vec![]; j.legs.len()];
    for c in &j.connectors {
        if let Some(k) = leg_of(c.from) {
            by_leg[k].push(c.id.idx);
        }
    }
    let approaches: Vec<usize> = (0..j.legs.len()).filter(|&k| !by_leg[k].is_empty()).collect();
    // pair opposite approaches into axes
    let mut groups: Vec<Vec<usize>> = vec![];
    let mut used = vec![false; j.legs.len()];
    let mut pairs: Vec<(f32, usize, usize)> = vec![];
    for (x, &a) in approaches.iter().enumerate() {
        for &b in &approaches[x + 1..] {
            let d = j.legs[a].heading.dot(j.legs[b].heading);
            if d < -0.7 {
                pairs.push((d, a, b));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, a, b) in pairs {
        if !used[a] && !used[b] {
            used[a] = true;
            used[b] = true;
            groups.push(vec![a, b]);
        }
    }
    for &a in &approaches {
        if !used[a] {
            groups.push(vec![a]);
        }
    }
    // a pair of approaches goes first
    groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
    let crossing_of_leg = |k: usize| j.legs[k].crossing.map(|c| c.idx);
    let all_walks: Vec<u16> = j.legs.iter().filter_map(|l| l.crossing.map(|c| c.idx)).collect();
    let mut phases: Vec<Phase> = vec![];
    let mv = |c: u16| j.connectors[c as usize].movement;
    let lanes_in = |k: usize| net.road(j.legs[k].road).map(|r| if j.legs[k].at_b { r.profile.lanes_fwd } else { r.profile.lanes_back }).unwrap_or(1);
    // Out of town a car that waits to turn across the traffic holds up everybody behind it on a one-lane approach: each
    // approach gets its own green there.
    let held_up = all_walks.is_empty() && groups.iter().any(|g| g.len() == 2 && g.iter().any(|&k| lanes_in(k) <= 1 && by_leg[k].iter().any(|&c| mv(c) == far)));
    // a green of their own only helps cars that turn across the traffic where they have a lane of their own: from a
    // shared lane the car at its head goes straight on more often than not, and everybody waits for an empty junction
    let has_turn_lane = |k: usize| {
        let across = |c: &u16| mv(*c) == far || mv(*c) == Movement::UTurn;
        let from = |c: &u16| j.connectors[*c as usize].from;
        by_leg[k].iter().filter(|c| across(c)).all(|c| by_leg[k].iter().filter(|d| from(d) == from(c)).all(across))
    };
    let split = groups.len() > 2 || held_up;
    let ped_only = cfg.pedestrian_phase.unwrap_or(split && !all_walks.is_empty());
    if !split {
        for g in &groups {
            let pair = g.len() == 2;
            let has_far = g.iter().any(|&k| by_leg[k].iter().any(|&c| mv(c) == far || mv(c) == Movement::UTurn));
            let prot = cfg.protected_turns.unwrap_or(pair && has_far && g.iter().any(|&k| lanes_in(k) >= 2 || j.legs[k].rank >= 4) && g.iter().all(|&k| has_turn_lane(k)));
            let names: Vec<String> = g.iter().map(|&k| net.road(j.legs[k].road).map(|r| r.name.clone()).unwrap_or_default()).collect();
            let label = names.join(" / ");
            if prot && pair && has_far {
                let mut m = vec![];
                for &k in g {
                    for &c in &by_leg[k] {
                        if mv(c) == far || mv(c) == Movement::UTurn || mv(c) == near {
                            m.push((c, true));
                        }
                    }
                }
                phases.push(Phase { name: format!("{label}: turns"), green_s: 0.0, movements: m, walk: vec![], min_green_s: 5.0, max_green_s: 30.0 });
            }
            let mut m = vec![];
            for &k in g {
                for &c in &by_leg[k] {
                    let x = mv(c);
                    if x == Movement::Straight || x == near {
                        m.push((c, true));
                    } else if x == far || x == Movement::UTurn {
                        m.push((c, !pair));
                    }
                }
            }
            let walk = if ped_only { vec![] } else { (0..j.legs.len()).filter(|k| !g.contains(k)).filter_map(crossing_of_leg).collect() };
            phases.push(Phase { name: label, green_s: 0.0, movements: m, walk, min_green_s: 7.0, max_green_s: 60.0 });
        }
    } else {
        for g in &groups {
            for &k in g {
                let name = net.road(j.legs[k].road).map(|r| r.name.clone()).unwrap_or_default();
                phases.push(Phase { name, green_s: 0.0, movements: by_leg[k].iter().map(|&c| (c, true)).collect(), walk: vec![], min_green_s: 7.0, max_green_s: 50.0 });
            }
        }
    }
    if ped_only && !all_walks.is_empty() {
        phases.push(Phase { name: "pedestrians".into(), green_s: 0.0, movements: vec![], walk: all_walks.clone(), min_green_s: 7.0, max_green_s: 30.0 });
    }
    // safety: no two protected movements that conflict, no protected movement over a walking crossing
    for ph in phases.iter_mut() {
        loop {
            let mut demote: Option<usize> = None;
            'scan: for x in 0..ph.movements.len() {
                let (a, pa) = ph.movements[x];
                if !pa {
                    continue;
                }
                let ca = &j.connectors[a as usize];
                if ca.crossings.iter().any(|(cx, _)| ph.walk.contains(&cx.idx)) {
                    demote = Some(x);
                    break;
                }
                for y in 0..ph.movements.len() {
                    let (b, pb) = ph.movements[y];
                    if b == a || !pb {
                        continue;
                    }
                    if ca.conflicts.iter().any(|c| c.other.idx == b) {
                        let cb = &j.connectors[b as usize];
                        demote = Some(if (ca.priority, a) < (cb.priority, b) { x } else { y });
                        break 'scan;
                    }
                }
            }
            match demote {
                Some(x) => ph.movements[x].1 = false,
                None => break,
            }
        }
    }
    // clearances
    let vmax = j.legs.iter().filter_map(|l| net.road(l.road)).map(|r| r.profile.speed).fold(8.0, f32::max);
    let yellow = cfg.yellow_s.unwrap_or((1.0 + vmax / 6.0).clamp(3.0, 5.0));
    let big = j.legs.iter().map(|l| l.edge).fold(0.0, f32::max) > 14.0;
    let all_red = cfg.all_red_s.unwrap_or(if big { 2.0 } else { 1.5 });
    let mut clearance = vec![];
    for x in &j.crossings {
        let len = geom::xz(x.points[1] - x.points[0]).length();
        clearance.push((x.id.idx, (len / 1.2).clamp(4.0, 25.0)));
    }
    let clear_of = |w: &[u16]| w.iter().map(|x| clearance.iter().find(|c| c.0 == *x).map(|c| c.1).unwrap_or(5.0)).fold(0.0, f32::max);
    // greens by demand (Webster)
    let hour = net.config.design_hour;
    let mut ys = vec![];
    for ph in phases.iter_mut() {
        let mut flow = 0.0f32;
        let turns = ph.name.ends_with(": turns");
        for &(c, prot) in &ph.movements {
            if !prot {
                continue;
            }
            let from = j.connectors[c as usize].from;
            // (few of a road's cars turn)
            let share = if turns { 0.25 } else { 1.0 };
            flow = flow.max(net.density_on(RoadId(from.road), hour) * share);
        }
        if ph.movements.is_empty() {
            flow = 150.0;
        }
        ph.min_green_s = ph.min_green_s.max(if ph.walk.is_empty() { 0.0 } else { 5.0 + clear_of(&ph.walk) });
        if let Some(m) = cfg.min_green_s {
            ph.min_green_s = ph.min_green_s.max(m);
        }
        ys.push((flow / 1800.0).clamp(0.02, 0.9));
    }
    let lost = phases.len() as f32 * (yellow + all_red);
    let ysum: f32 = ys.iter().sum();
    let c_opt = if ysum >= 0.9 { 120.0 } else { ((1.5 * lost + 5.0) / (1.0 - ysum)).clamp(45.0, 120.0) };
    for (ph, y) in phases.iter_mut().zip(&ys) {
        ph.green_s = ((c_opt - lost) * y / ysum.max(1e-3)).max(ph.min_green_s).max(5.0);
        ph.max_green_s = cfg.max_green_s.unwrap_or(ph.green_s * 1.6).max(ph.min_green_s);
    }
    if let Some(g) = &cfg.greens {
        for (ph, v) in phases.iter_mut().zip(g) {
            ph.green_s = v.max(1.0);
        }
    }
    if let Some(c) = cfg.cycle_s {
        let gsum: f32 = phases.iter().map(|p| p.green_s).sum();
        let room = (c - lost).max(phases.len() as f32 * 3.0);
        for ph in phases.iter_mut() {
            ph.green_s = (ph.green_s * room / gsum.max(1e-3)).max(3.0);
        }
    }
    let cycle = phases.iter().map(|p| p.green_s + yellow + all_red).sum();
    let mut ctl = SignalController { junction: jid, mode: cfg.mode, phases, yellow_s: yellow, all_red_s: all_red, offset_s: cfg.offset_s, cycle_s: cycle, gap_s: cfg.gap_s.unwrap_or(3.0), clearance, rt: Runtime::default() };
    ctl.ensure_rt();
    ctl
}

impl RoadNetwork {
    /// Change a junction's signal timing (kept through rebuilds); `control` can also switch a junction to or
    /// from signals. Returns the new controller, if any.
    pub fn set_signal(&mut self, jid: JunctionId, control: Option<Control>, cfg: Option<SignalConfig>) -> Result<Rebuilt, String> {
        let j = self.junctions.get_mut(jid.0 as usize).and_then(|x| x.as_mut()).ok_or("no such junction")?;
        if let Some(c) = control {
            j.control_override = Some(c);
        }
        if let Some(c) = cfg {
            j.signal_config = Some(c);
        }
        Ok(self.rebuild(&[jid]))
    }

    /// Coordinate the signals of a corridor (junctions in order) for a green wave at `speed` m/s: one common
    /// cycle, and each junction's offset set so the phase that serves the corridor starts when a platoon from
    /// the previous junction arrives.
    pub fn green_wave(&mut self, corridor: &[JunctionId], speed: f32) -> Result<Vec<(JunctionId, f32)>, String> {
        let sig: Vec<JunctionId> = corridor.iter().copied().filter(|j| self.junction(*j).map(|x| x.signal.is_some()).unwrap_or(false)).collect();
        if sig.len() < 2 {
            return Err("a green wave needs at least two signalled junctions".into());
        }
        let cycle = sig.iter().map(|j| self.junction(*j).unwrap().signal.as_ref().unwrap().cycle_s).fold(0.0, f32::max);
        let mut out = vec![];
        let mut dist = 0.0;
        let mut prev = self.junction(sig[0]).unwrap().pos;
        for (k, &jid) in sig.iter().enumerate() {
            let pos = self.junction(jid).unwrap().pos;
            if k > 0 {
                dist += geom::xz(pos - prev).length();
            }
            // the phase serving traffic arriving from the previous junction (or heading to the next)
            let toward = if k > 0 { geom::xz(prev - pos) } else { geom::xz(self.junction(sig[1]).unwrap().pos - pos) };
            let j = self.junction(jid).unwrap();
            let ctl = j.signal.as_ref().unwrap();
            let leg = j.legs.iter().enumerate().max_by(|a, b| a.1.heading.dot(toward.normalize_or_zero()).total_cmp(&b.1.heading.dot(toward.normalize_or_zero()))).map(|x| x.0);
            let mut start = 0.0;
            let mut acc = 0.0;
            for p in &ctl.phases {
                let serves = p.movements.iter().any(|(c, prot)| *prot && j.connectors.get(*c as usize).map(|cc| cc.movement == Movement::Straight && leg.map(|l| j.legs[l].road.0 == cc.from.road).unwrap_or(false)).unwrap_or(false));
                if serves {
                    start = acc;
                    break;
                }
                acc += p.green_s + ctl.yellow_s + ctl.all_red_s;
            }
            let offset = ((dist / speed.max(1.0)) - start).rem_euclid(cycle);
            let mut cfg = j.signal_config.clone().unwrap_or_default();
            cfg.cycle_s = Some(cycle);
            cfg.offset_s = offset;
            self.junctions[jid.0 as usize].as_mut().unwrap().signal_config = Some(cfg);
            self.rebuild_signal(jid);
            out.push((jid, geom::r2(offset)));
            prev = pos;
        }
        Ok(out)
    }

    /// Re-plan one junction's controller from its stored config (no geometry change).
    pub fn rebuild_signal(&mut self, jid: JunctionId) {
        let Some(j) = self.junction(jid) else { return };
        if j.control != Some(Control::Signal) {
            return;
        }
        let cfg = j.signal_config.clone();
        let ctl = plan(self, jid, cfg.as_ref());
        self.junctions[jid.0 as usize].as_mut().unwrap().signal = Some(ctl);
    }

    /// Advance actuated controllers to time t (call every frame or so).
    pub fn update_signals(&mut self, t: f64) {
        for j in self.junctions.iter_mut().flatten() {
            if let Some(s) = &mut j.signal {
                s.update(t);
            }
        }
    }

    /// A vehicle waiting on (or approaching) connector c calls for green (actuated signals).
    pub fn detector_call(&mut self, c: ConnectorId, t: f64) {
        if let Some(s) = self.junctions.get_mut(c.junction as usize).and_then(|j| j.as_mut()).and_then(|j| j.signal.as_mut()) {
            s.detector_call(c.idx, false, t);
        }
    }

    /// Signal at a pelican crossing for traffic on its lanes, or at a junction crossing.
    pub fn crossing_vehicle_state(&self, x: CrossingId, t: f64) -> SignalState {
        self.crossing(x).and_then(|c| c.signal).map(|s| s.vehicle(t)).unwrap_or(SignalState::Off)
    }
}
