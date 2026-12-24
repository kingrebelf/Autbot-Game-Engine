//! The soft-body vehicle simulation, after BeamNG's: the vehicle is point masses (nodes) joined by damped
//! springs (beams), stepped at 2000 Hz. Beams pushed or pulled past their `beamDeform` force take a new rest
//! length for good (dents, bent frames); past `beamStrength` they break (parts come off). Tyres are rings of
//! nodes held out by air pressure and touch the ground node by node, with Coulomb friction. Steering moves
//! hydros; the engine turns the wheels through the gearbox and differentials the jbeam describes.
//!
//! Everything is in the site frame of the body the vehicle is on: metres, +Y up (see rigid.rs).

use super::def::*;
use super::drivetrain::Drivetrain;
use super::grip::{Grip, Grips, Law, Under};
use glam::DVec3;

/// Simulation rate, steps per second (BeamNG's physics runs at 2000 Hz too).
pub const RATE: f64 = 2000.0;
const MAX_NODE_SPEED: f64 = 150.0;
const PSI: f64 = 6894.757;
/// Steps between looks at the wind, and at which nodes are near the ground.
const HOLD: u64 = 8;

/// How a game wants its vehicles to behave (`set_vehicle_physics`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PhysicsCfg {
    /// softbody (BeamNG-like: dents and breaks), durable (the same handling, no damage), arcade
    /// (no damage, more grip, every assist), off (no vehicle simulation)
    pub profile: String,
    /// permanent deformation on/off
    pub damage: bool,
    /// multiplies how much force it takes to dent (beamDeform) and to break (beamStrength) a beam
    pub damage_scale: f64,
    /// beams may snap
    pub breaking: bool,
    /// multiplies tyre and ground friction
    pub grip: f64,
    pub abs: bool,
    /// stability control: brakes single wheels to hold the yaw rate the steering asks for
    pub esc: bool,
    /// ABS only on the wheels the mod gives it (`enableABS`); false: `abs` counts for every wheel
    pub mod_aids: bool,
    /// brakes heat up and fade where the mod gives them thermals
    pub brake_fade: bool,
    /// the engine, turbo, radiator and shafts can be damaged (over-revving, over-torque, overheating, crashes)
    pub engine_damage: bool,
    /// a dragged-down engine stalls (it restarts by itself while the gearbox shifts by itself)
    pub engine_stall: bool,
    /// fuel is burnt and can run out
    pub fuel_use: bool,
    /// traction control: cuts the engine while the driven wheels spin
    pub tcs: bool,
    /// automatic gear changes; false: the driver (or an agent) shifts
    pub auto_gearbox: bool,
    /// steering is slowed and limited with speed, as BeamNG's keyboard steering filter does
    pub steering_assist: bool,
    /// multiplies the grip of every surface (grip.rs: asphalt 1, gravel 0.6, snow 0.3, ice 0.1...)
    pub ground_friction: f64,
    /// multiplies the air drag and lift of the vehicles' triangles
    pub aero: f64,
    /// steps per second (2000 like BeamNG; lower is faster and less exact, higher is stiffer and steadier)
    pub rate: f64,
    /// simulation levels (full soft body, rigid, light, abstract), their budgets and radii, and car-to-car
    /// collisions (levels.rs)
    pub levels: super::levels::LevelCfg,
}

impl Default for PhysicsCfg {
    fn default() -> Self {
        PhysicsCfg::profile("softbody").unwrap()
    }
}

pub const PROFILES: &[&str] = &["softbody", "durable", "arcade", "off"];

impl PhysicsCfg {
    pub fn profile(name: &str) -> Option<PhysicsCfg> {
        let base = PhysicsCfg {
            profile: name.into(),
            damage: true,
            damage_scale: 1.0,
            breaking: true,
            grip: 1.0,
            abs: true,
            esc: false,
            mod_aids: false,
            brake_fade: true,
            engine_damage: true,
            engine_stall: true,
            fuel_use: false,
            tcs: false,
            auto_gearbox: true,
            steering_assist: true,
            ground_friction: 1.0,
            aero: 1.0,
            rate: RATE,
            levels: Default::default(),
        };
        Some(match name {
            "softbody" => base,
            "durable" => PhysicsCfg { damage: false, breaking: false, engine_damage: false, ..base },
            "arcade" => PhysicsCfg { damage: false, breaking: false, grip: 1.35, tcs: true, esc: true, brake_fade: false, engine_damage: false, engine_stall: false, ..base },
            "off" => PhysicsCfg { damage: false, breaking: false, ..base },
            _ => return None,
        })
    }
}

/// What the driver does, all in 0..1 except steering (-1 left .. +1 right).
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Controls {
    pub throttle: f64,
    pub brake: f64,
    pub steer: f64,
    pub handbrake: f64,
    /// 0 = automatic; otherwise the clutch pedal (1 = pressed)
    pub clutch: f64,
}

#[derive(Clone)]
pub struct Beam {
    pub a: u32,
    pub b: u32,
    pub kind: BeamKind,
    pub k: f64,
    pub c: f64,
    pub rest: f64,
    /// rest length when built (for damage and repair)
    pub rest0: f64,
    pub deform: f64,
    pub strength: f64,
    pub short: f64,
    pub long: f64,
    pub lim_k: f64,
    pub lim_c: f64,
    pub lim_c_reb: f64,
    pub c_reb: f64,
    pub c_fast: f64,
    pub c_reb_fast: f64,
    pub split: f64,
    pub k_exp: f64,
    pub c_exp: f64,
    pub deform_limit: f64,
    pub deform_limit_exp: f64,
    pub broken: bool,
    pub group: u32,
    /// breaking this beam does not break its group (breakGroupType 1)
    pub passive: bool,
}

pub struct Torsion {
    pub(crate) n: [u32; 4],
    pub(crate) k: f64,
    pub(crate) c: f64,
    deform: f64,
    strength: f64,
    rest: f64,
    last: f64,
    broken: bool,
    /// lengths of its three arms at spawn
    arms: [f64; 3],
}

pub struct Wheel {
    pub def: WheelDef,
    /// +1 if a positive spin about node1 -> node2 rolls the vehicle forward
    pub fwd: f64,
    /// angular speed, rad/s, positive rolling forward
    pub omega: f64,
    /// torque from the drivetrain this step (N m, positive forward)
    pub drive: f64,
    /// brake torque available this step (N m)
    pub brake: f64,
    pub punctured: bool,
    /// the tyre nodes touching something now
    pub contacts: u32,
    /// how far the contact patch slides, m/s
    pub slip: f64,
    pub load: f64,
    /// force the ground holds the rolling wheel back with (sand, mud, snow), N
    pub hold: f64,
    /// how the tyre holds (grip.rs)
    pub law: Law,
    pub abs_cut: f64,
    pub broken_axle: bool,
    /// the powertrain can drive it
    pub driven: bool,
    /// brake pressure, heat and the aids' state (aids.rs)
    pub aid: super::aids::WheelAid,
    axle_beams: Vec<u32>,
}

/// Cached ground around the vehicle: heights on a grid, sampled bilinearly (the procedural terrain is far
/// too slow to evaluate 2000 times a second per node).
pub struct Ground {
    pub x0: f64,
    pub z0: f64,
    pub cell: f64,
    pub n: usize,
    pub h: Vec<f64>,
    pub version: usize,
    pub sea: Option<f64>,
    /// what the ground is at each place of the grid (empty: asphalt), and how that holds in this weather
    pub under: Vec<Under>,
    pub grips: Grips,
}

impl Ground {
    pub fn empty() -> Ground {
        Ground { x0: 0.0, z0: 0.0, cell: 0.5, n: 0, h: vec![], version: usize::MAX, sea: None, under: vec![], grips: Grips::default() }
    }

    pub fn covers(&self, x: f64, z: f64, margin: f64) -> bool {
        let span = self.cell * (self.n.max(1) - 1) as f64;
        self.n > 0 && x >= self.x0 + margin && z >= self.z0 + margin && x <= self.x0 + span - margin && z <= self.z0 + span - margin
    }

    pub fn build(cx: f64, cz: f64, cell: f64, n: usize, ground: &dyn Fn(f64, f64) -> f64) -> Ground {
        let span = cell * (n - 1) as f64;
        let x0 = ((cx - span * 0.5) / cell).floor() * cell;
        let z0 = ((cz - span * 0.5) / cell).floor() * cell;
        let h: Vec<f64> = (0..n * n).map(|i| ground(x0 + (i % n) as f64 * cell, z0 + (i / n) as f64 * cell)).collect();
        Ground { x0, z0, cell, n, h, version: 0, sea: None, under: vec![], grips: Grips::default() }
    }

    /// What lies at (x, z).
    #[inline]
    pub fn under(&self, x: f64, z: f64) -> Under {
        if self.under.is_empty() {
            return Under::Asphalt;
        }
        let at = |v: f64, o: f64| (((v - o) / self.cell + 0.5).max(0.0) as usize).min(self.n - 1);
        self.under.get(at(z, self.z0) * self.n + at(x, self.x0)).copied().unwrap_or_default()
    }

    /// How the ground holds at (x, z).
    #[inline]
    pub fn grip(&self, x: f64, z: f64) -> &Grip {
        self.grips.of(self.under(x, z))
    }

    /// Height and (unnormalised) normal at (x, z).
    #[inline]
    pub fn at(&self, x: f64, z: f64) -> (f64, DVec3) {
        if self.n < 2 {
            return (-1.0e9, DVec3::Y);
        }
        let fx = ((x - self.x0) / self.cell).clamp(0.0, (self.n - 2) as f64 + 0.999);
        let fz = ((z - self.z0) / self.cell).clamp(0.0, (self.n - 2) as f64 + 0.999);
        let (ix, iz) = (fx as usize, fz as usize);
        let (tx, tz) = (fx - ix as f64, fz - iz as f64);
        let i = iz * self.n + ix;
        let (h00, h10, h01, h11) = (self.h[i], self.h[i + 1], self.h[i + self.n], self.h[i + self.n + 1]);
        let h = h00 * (1.0 - tx) * (1.0 - tz) + h10 * tx * (1.0 - tz) + h01 * (1.0 - tx) * tz + h11 * tx * tz;
        let dhx = ((h10 - h00) * (1.0 - tz) + (h11 - h01) * tz) / self.cell;
        let dhz = ((h01 - h00) * (1.0 - tx) + (h11 - h10) * tx) / self.cell;
        (h, DVec3::new(-dhx, 1.0, -dhz))
    }
}

/// A vertical cylinder something can hit (a tree trunk), in the site frame.
#[derive(Clone, Copy, Debug)]
pub struct Trunk {
    pub x: f64,
    pub z: f64,
    pub base: f64,
    pub radius: f64,
    pub height: f64,
    /// joules of impact taken this step (for felling)
    pub id: u64,
}

/// A box something can hit (a static entity with a collider), in the site frame.
#[derive(Clone, Copy, Debug)]
pub struct Obb {
    pub center: DVec3,
    /// unit axes
    pub axes: [DVec3; 3],
    pub half: DVec3,
}

#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct Damage {
    /// beams broken since spawn or repair
    pub broken: usize,
    /// beams permanently bent
    pub deformed: usize,
    /// work done bending and breaking, joules
    pub energy: f64,
    /// break groups that came apart (doors, bumpers, wheels)
    pub groups: Vec<String>,
    /// tyres let down
    pub punctured: Vec<String>,
}

pub struct Sim {
    pub x: Vec<DVec3>,
    pub v: Vec<DVec3>,
    f: Vec<DVec3>,
    pub inv_m: Vec<f64>,
    pub m: Vec<f64>,
    pub(crate) fric: Vec<f64>,
    pub(crate) sfric: Vec<f64>,
    pub collide: Vec<bool>,
    pub beams: super::beams::Beams,
    groups: Vec<String>,
    group_broken: Vec<bool>,
    hydros: Vec<(HydroDef, f64)>,
    pub(crate) torsion: Vec<Torsion>,
    slides: Vec<SlideDef>,
    pub(crate) aero: Vec<TriangleDef>,
    pub wheels: Vec<Wheel>,
    pub dt_rest: f64,
    pub drivetrain: Drivetrain,
    pub controls: Controls,
    /// steering as applied (after the filter), -1..1
    pub steer_now: f64,
    pub ground: Ground,
    pub trunks: Vec<Trunk>,
    /// joules each trunk took this frame, by index into `trunks`
    pub trunk_hits: Vec<f64>,
    pub boxes: Vec<Obb>,
    pub damage: Damage,
    /// newly broken groups / punctures since the caller last took them
    pub news: Vec<String>,
    /// index of the reference, back, left and up nodes
    pub refn: [usize; 4],
    /// spawn-time vectors in vehicle space for the ref frame
    pub mass: f64,
    /// nodes whose inertia was raised for stability (light nodes on very stiff beams)
    pub stabilised: usize,
    pub gravity: f64,
    pub air_density: f64,
    pub time: f64,
    pub steps: u64,
    /// the frame the solver last saw: (centre of mass, velocity)
    pub com: DVec3,
    pub com_v: DVec3,
    /// rest lengths at spawn for `repair`, and positions in vehicle space
    pub spawn_local: Vec<DVec3>,
    pub cfg_damage: bool,
    pub cfg_breaking: bool,
    /// which wheel each tyre or hub node belongs to (-1: none)
    node_wheel: Vec<i32>,
    /// air volume of each tyre at spawn (m^3)
    tyre_volume0: Vec<f64>,
    /// steady forces (N) added to each node every step until changed: aero, boat and aircraft profiles
    /// from the vehicle's tuning (tuning.rs); empty for none
    pub extra_force: Vec<DVec3>,
    /// what stands in the way (bodies.rs)
    pub near: super::bodies::Near,
    /// the water in and around it (water.rs)
    pub flood: super::water::Flood,
    /// its nodes move on their own (the full level)
    pub soft: bool,
    /// shock absorbers (their beams carry no damping of their own)
    pub dampers: Vec<super::dampers::Damper>,
    pub aids: super::aids::Aids,
    pub deform: super::deform::Deform,
    /// what has come off (stray.rs)
    pub strays: super::stray::Strays,
    /// weight, steady forces and the wind on each node, worked out every few steps
    steady: Vec<DVec3>,
    /// the collision nodes near enough to the ground to reach it before they are looked up again
    low: Vec<u32>,
    /// triangle drag and lift as built (a torn triangle loses them)
    aero0: Vec<(f64, f64)>,
}

fn len_or(v: DVec3) -> (f64, DVec3) {
    let l = v.length();
    if l > 1e-9 { (l, v / l) } else { (0.0, DVec3::X) }
}

/// BeamNG vehicle space (x left, y back, z up) to the site frame turned by `yaw` (radians, 0 = facing -Z).
pub fn to_site(p: DVec3, yaw: f64, origin: DVec3) -> DVec3 {
    let q = DVec3::new(-p.x, p.z, p.y);
    let (s, c) = yaw.sin_cos();
    // yaw turns from north (-Z) towards east (+X): a vector facing -Z ends up facing (sin, 0, -cos)
    DVec3::new(q.x * c - q.z * s, q.y, q.x * s + q.z * c) + origin
}

impl Sim {
    pub fn new(d: &VehicleDef, origin: DVec3, yaw: f64, cfg: &PhysicsCfg) -> Sim {
        let n = d.nodes.len();
        let x: Vec<DVec3> = d.nodes.iter().map(|nd| to_site(nd.pos, yaw, origin)).collect();
        let m: Vec<f64> = d.nodes.iter().map(|nd| nd.mass).collect();
        let mut groups: Vec<String> = vec![String::new()];
        let dmg = cfg.damage_scale.max(0.01);
        let mut beams: Vec<Beam> = d
            .beams
            .iter()
            .map(|bd| {
                let l0 = (x[bd.b] - x[bd.a]).length().max(1e-4);
                let rest = l0 * bd.precompression + bd.precompression_range;
                let group = if bd.break_group.is_empty() {
                    0
                } else {
                    match groups.iter().position(|g| *g == bd.break_group) {
                        Some(i) => i as u32,
                        None => {
                            groups.push(bd.break_group.clone());
                            (groups.len() - 1) as u32
                        }
                    }
                };
                let short = match bd.short_range { Some(r) => (rest - r).max(0.0), None => rest * (1.0 - bd.short_bound).max(0.0) };
                let long = match bd.long_range { Some(r) => rest + r, None => rest * (1.0 + bd.long_bound) };
                Beam {
                    a: bd.a as u32,
                    b: bd.b as u32,
                    kind: bd.kind,
                    k: bd.spring.max(0.0),
                    c: bd.damp.max(0.0),
                    rest,
                    rest0: rest,
                    deform: if cfg.damage { bd.deform * dmg } else { f64::MAX },
                    strength: if cfg.breaking { (bd.strength * dmg).max(1.0) } else { f64::MAX },
                    short,
                    long,
                    lim_k: bd.limit_spring,
                    lim_c: bd.limit_damp,
                    lim_c_reb: bd.limit_damp_rebound,
                    c_reb: bd.damp_rebound.max(0.0),
                    c_fast: if bd.damp_fast.is_nan() { bd.damp } else { bd.damp_fast },
                    c_reb_fast: if bd.damp_rebound_fast.is_nan() { bd.damp_rebound } else { bd.damp_rebound_fast },
                    split: bd.damp_split,
                    k_exp: bd.spring_expansion,
                    c_exp: bd.damp_expansion,
                    deform_limit: bd.deform_limit,
                    deform_limit_exp: bd.deform_limit_expansion,
                    broken: false,
                    group,
                    passive: bd.break_group_passive,
                }
            })
            .collect();
        // hydros keep their length at spawn as the centre of their travel
        for b in beams.iter_mut() {
            if b.kind == BeamKind::Bounded && b.long <= b.short {
                b.long = b.short + 1e-3;
            }
        }
        // light nodes on very stiff beams would make an explicit step blow up: give them just enough inertia
        let dt = 1.0 / cfg.rate.clamp(500.0, 8000.0);
        let (mut ks, mut cs): (Vec<(usize, f64)>, Vec<(usize, f64)>) = (vec![], vec![]);
        // shock absorbers are solved on their own (dampers.rs); their mounts count as springs
        let mut dampers: Vec<super::dampers::Damper> = vec![];
        for (i, bd) in d.beams.iter().enumerate() {
            if super::dampers::is_damper(&beams[i]) {
                dampers.push(super::dampers::Damper::take(i, &mut beams[i], bd.damp_split_rebound, bd.damp_cutoff_hz));
                ks.push((bd.a, super::dampers::MOUNT));
                ks.push((bd.b, super::dampers::MOUNT));
            }
        }
        for b in &beams {
            let k = b.k.max(b.lim_k).max(b.k_exp).min(1.0e9);
            let c = b.c.max(b.c_reb).max(b.lim_c).max(b.c_exp).min(1.0e7);
            for i in [b.a as usize, b.b as usize] {
                ks.push((i, k));
                cs.push((i, c));
            }
        }
        // torsion bars and slide nodes are springs too: a torsion bar of k N m/rad acts on a node at distance r
        // from its axis like a k / r^2 N/m spring
        let bars: Vec<[f64; 2]> = d
            .torsion
            .iter()
            .map(|t| {
                let (p2, p3) = (x[t.n[1]], x[t.n[2]]);
                let ax = (p3 - p2).normalize_or_zero();
                let mut most = [0.0f64; 2];
                for &i in &[t.n[0], t.n[3]] {
                    let r = x[i] - p2;
                    let r2 = (r - ax * r.dot(ax)).length_squared().max(1e-4);
                    let (k, c) = ((t.spring / r2).min(1.0e9), t.damp / r2);
                    for j in [i, t.n[1], t.n[2]] {
                        ks.push((j, k));
                    }
                    cs.push((i, c));
                    most = [most[0].max(k), most[1].max(c)];
                }
                most
            })
            .collect();
        for sl in &d.slides {
            for &i in sl.rail.iter().chain([&sl.node]) {
                ks.push((i, sl.spring.min(5.0e6)));
            }
        }
        // An explicit step blows up when a node's beams are too stiff (or too damped) for its mass at this step
        // rate. Rather than make such nodes heavier (which would make the whole car sluggish), the stiffest of
        // their beams are capped just enough (stability.rs); springs and dampers a driver can feel stay as given.
        use super::stability::kept;
        let kcap = super::stability::spring_caps(n, &ks, |i| 1.6 * m[i] / (dt * dt));
        let ccap = super::stability::caps(n, &cs, |i| 0.6 * m[i] / dt);
        let stabilised = (0..n).filter(|&i| kcap[i].is_finite() || ccap[i].is_finite()).count();
        for b in beams.iter_mut() {
            let (ia, ib) = (b.a as usize, b.b as usize);
            let k = kcap[ia].min(kcap[ib]);
            // a softened beam yields when it holds the energy the stiff one would, so a crash crumples as it
            // should and does not bounce back, and a suspension arm does not bend under full throttle; it still
            // breaks at the same force, or wheels would come off
            let soft = kept(b.k, k);
            if soft < b.k && b.deform.is_finite() {
                b.deform *= (soft / b.k).sqrt();
            }
            for v in [&mut b.k, &mut b.k_exp, &mut b.lim_k] {
                *v = kept(*v, k);
            }
            let c = ccap[ia].min(ccap[ib]);
            for v in [&mut b.c, &mut b.c_reb, &mut b.c_fast, &mut b.c_reb_fast, &mut b.lim_c, &mut b.lim_c_reb, &mut b.c_exp] {
                *v = v.min(c);
            }
        }
        for dm in dampers.iter_mut() {
            let b = &beams[dm.beam];
            dm.mount = kept(dm.mount, kcap[b.a as usize].min(kcap[b.b as usize]));
        }
        let inv_m: Vec<f64> = (0..n).map(|i| 1.0 / m[i].max(1e-3)).collect();
        let mut wheels = vec![];
        for w in &d.wheels {
            let a = (x[w.node2] - x[w.node1]).normalize_or_zero();
            // forward is the vehicle's -Y in its own space
            let fwd_dir = to_site(DVec3::new(0.0, -1.0, 0.0), yaw, DVec3::ZERO);
            let sgn = if a.cross(DVec3::Y).dot(fwd_dir) >= 0.0 { 1.0 } else { -1.0 };
            let axle_beams = d.beams.iter().enumerate().filter(|(_, b)| !b.name.is_empty() && w.axle_beams.contains(&b.name)).map(|(i, _)| i as u32).collect();
            wheels.push(Wheel { def: w.clone(), fwd: sgn, omega: 0.0, drive: 0.0, brake: 0.0, punctured: false, contacts: 0, slip: 0.0, load: 0.0, hold: 0.0, law: Law::of(&w.tire), abs_cut: 0.0, broken_axle: false, driven: false, aid: Default::default(), axle_beams });
        }
        let drivetrain = Drivetrain::new(d);
        for (w, on) in wheels.iter_mut().zip(&drivetrain.driven) {
            w.driven = *on;
        }
        let aids = super::aids::Aids::new(d);
        let refn = [d.ref_nodes[0].unwrap_or(0), d.ref_nodes[1].unwrap_or(0), d.ref_nodes[2].unwrap_or(0), d.ref_nodes[3].unwrap_or(0)];
        let torsion = d
            .torsion
            .iter()
            .zip(&bars)
            .map(|(t, most)| {
                let n = [t.n[0] as u32, t.n[1] as u32, t.n[2] as u32, t.n[3] as u32];
                let phi = dihedral(x[t.n[0]], x[t.n[1]], x[t.n[2]], x[t.n[3]]);
                let ks = t.n.iter().map(|&i| kept(most[0], kcap[i]) / most[0].max(1e-9)).fold(1.0, f64::min);
                let cs = t.n.iter().map(|&i| ccap[i] / most[1].max(1e-9)).fold(1.0, f64::min);
                Torsion { n, k: t.spring * ks, c: t.damp * cs, deform: if cfg.damage { t.deform * dmg } else { f64::MAX }, strength: if cfg.breaking { t.strength * dmg } else { f64::MAX }, rest: phi, last: phi, broken: false, arms: [(x[n[1] as usize] - x[n[0] as usize]).length(), (x[n[2] as usize] - x[n[1] as usize]).length(), (x[n[3] as usize] - x[n[2] as usize]).length()] }
            })
            .collect();
        let hydros = d.hydros.iter().map(|h| (h.clone(), 0.0)).collect();
        let mass = m.iter().sum();
        let ng = groups.len();
        let mut s = Sim {
            v: vec![DVec3::ZERO; n],
            f: vec![DVec3::ZERO; n],
            inv_m,
            fric: d.nodes.iter().map(|nd| nd.friction).collect(),
            sfric: d.nodes.iter().map(|nd| nd.sliding_friction).collect(),
            collide: d.nodes.iter().map(|nd| nd.collision && nd.static_collision).collect(),
            beams: beams.into(),
            groups,
            group_broken: vec![false; ng],
            hydros,
            torsion,
            strays: Default::default(),
            slides: d.slides.iter().map(|sl| SlideDef { spring: sl.rail.iter().chain([&sl.node]).fold(sl.spring.min(5.0e6), |k, &i| kept(k, kcap[i])), ..sl.clone() }).collect(),
            aero: d.triangles.clone(),
            wheels,
            dt_rest: 0.0,
            drivetrain,
            aids,
            deform: super::deform::Deform::new(d),
            aero0: d.triangles.iter().map(|t| (t.drag, t.lift)).collect(),
            controls: Controls::default(),
            steer_now: 0.0,
            ground: Ground::empty(),
            trunks: vec![],
            trunk_hits: vec![],
            boxes: vec![],
            damage: Damage::default(),
            news: vec![],
            refn,
            mass,
            stabilised,
            gravity: 9.81,
            air_density: 1.225,
            time: 0.0,
            steps: 0,
            com: DVec3::ZERO,
            com_v: DVec3::ZERO,
            spawn_local: d.nodes.iter().map(|nd| nd.pos).collect(),
            cfg_damage: cfg.damage,
            cfg_breaking: cfg.breaking,
            near: Default::default(),
            flood: Default::default(),
            soft: true,
            node_wheel: {
                let mut v = vec![-1; n];
                for (wi, w) in d.wheels.iter().enumerate() {
                    for &i in w.tire_nodes.iter().chain(w.hub_nodes.iter()) {
                        v[i] = wi as i32;
                    }
                }
                v
            },
            tyre_volume0: d.wheels.iter().map(|w| tyre_volume(&x, &w.pressure_tris)).collect(),
            extra_force: vec![],
            steady: vec![],
            low: vec![],
            dampers,
            x,
            m,
        };
        s.update_com();
        s
    }

    pub fn update_com(&mut self) {
        let mut c = DVec3::ZERO;
        let mut v = DVec3::ZERO;
        let mut mass = self.mass;
        for i in 0..self.x.len() {
            c += self.x[i] * self.m[i];
            v += self.v[i] * self.m[i];
        }
        for (i, _) in self.strays.off.iter().enumerate().filter(|(_, off)| **off) {
            c -= self.x[i] * self.m[i];
            v -= self.v[i] * self.m[i];
            mass -= self.m[i];
        }
        self.com = c / mass.max(1e-6);
        self.com_v = v / mass.max(1e-6);
    }

    /// Pairs of nodes held together by something other than a beam: torsion bars, slides.
    pub(crate) fn other_links(&self) -> Vec<(u32, u32)> {
        let bars = self.torsion.iter().filter(|t| !t.broken).flat_map(|t| [(t.n[0], t.n[1]), (t.n[1], t.n[2]), (t.n[2], t.n[3])]);
        let slides = self.slides.iter().flat_map(|s| s.rail.iter().map(|r| (s.node as u32, *r as u32)));
        bars.chain(slides).collect()
    }

    /// The vehicle's axes in the site frame from its reference nodes: (forward, up, left).
    pub fn axes(&self) -> (DVec3, DVec3, DVec3) {
        let [r, b, l, u] = self.refn;
        let back = (self.x[b] - self.x[r]).normalize_or(DVec3::Z);
        let left0 = (self.x[l] - self.x[r]).normalize_or(-DVec3::X);
        // (left x back = up and back x up = left in a right-handed frame)
        let mut up = left0.cross(back).normalize_or(DVec3::Y);
        if r != u && (self.x[u] - self.x[r]).dot(up) < 0.0 {
            up = -up;
        }
        let left = back.cross(up).normalize_or(left0);
        (-back, up, left)
    }

    /// Forward speed, m/s (negative when reversing).
    pub fn speed(&self) -> f64 {
        self.com_v.dot(self.axes().0)
    }

    /// The damping rates of a beam, whether it is stepped as a shock absorber or as a plain beam.
    pub fn rates(&self, beam: usize) -> super::dampers::Rates {
        match self.dampers.iter().find(|d| d.beam == beam) {
            Some(d) => d.rates,
            None => {
                let b = &self.beams[beam];
                super::dampers::Rates { bump: b.c, bump_fast: b.c_fast, rebound: b.c_reb, rebound_fast: b.c_reb_fast }
            }
        }
    }

    pub fn set_rates(&mut self, beam: usize, r: super::dampers::Rates) {
        match self.dampers.iter_mut().find(|d| d.beam == beam) {
            Some(d) => d.rates = r,
            None => {
                let b = &mut self.beams[beam];
                (b.c, b.c_fast, b.c_reb, b.c_reb_fast) = (r.bump, r.bump_fast, r.rebound, r.rebound_fast);
            }
        }
    }

    /// Advance by `dt` seconds of real time, in fixed steps.
    pub fn advance(&mut self, dt: f64, cfg: &PhysicsCfg) {
        let h = 1.0 / cfg.rate.clamp(500.0, 8000.0);
        self.dt_rest += dt.clamp(0.0, 0.1);
        // at most 0.1 s of simulation per frame: a long hitch slows the car down instead of freezing the game
        let mut n = 0;
        self.frame_begin(dt, cfg);
        while self.dt_rest >= h && n < (0.1 / h) as usize {
            self.step(h, cfg);
            self.dt_rest -= h;
            n += 1;
        }
        self.update_com();
    }

    /// Once a frame before its steps: drivetrain (pedals, gears, aids), steering, ABS. `advance` calls it; a
    /// caller stepping several vehicles together (levels.rs) calls it and then `step` itself.
    pub fn frame_begin(&mut self, dt: f64, cfg: &PhysicsCfg) {
        super::water::prepare(self, dt);
        super::bodies::prepare(self, dt);
        self.steady.clear();
        let speed = self.speed();
        self.drivetrain.frame(&self.controls, speed, cfg, &self.wheels, dt);
        self.steering(dt, cfg, speed);
        super::stray::look(self);
        // what bent or broke since the last frame reaches the machinery (deform.rs)
        self.deform.scan(&self.beams, self.damage.broken, &mut self.drivetrain, &mut self.aero, &mut self.news, cfg.engine_damage);
    }

    /// The brake and stability controllers, at their own rate (aids.rs). Speeds come from the reference nodes
    /// and the axles, so it costs next to nothing.
    fn aids_step(&mut self, h: f64, cfg: &PhysicsCfg) {
        let m = self.motion();
        let (fwd, x, v) = (self.axes().0, &self.x, &self.v);
        let hub = |w: &Wheel| {
            let (a, b) = (w.def.node1, w.def.node2);
            let ax = x[b] - x[a];
            let mut dir = ax.cross(DVec3::Y).normalize_or(fwd);
            if dir.dot(fwd) < 0.0 {
                dir = -dir;
            }
            (v[a] + v[b]).dot(dir) * 0.5
        };
        let mu = cfg.ground_friction * cfg.grip * self.ground.grip(self.com.x, self.com.z).peak;
        if let Some(cut) = self.aids.step(h, &mut self.wheels, &self.drivetrain.applied, self.steer_now, cfg, m, hub, mu) {
            self.drivetrain.cut = cut;
        }
    }

    /// Speed forward and to the left, and yaw rate (positive turning right), from the reference nodes.
    pub fn motion(&self) -> super::aids::Motion {
        let (f, up, left) = self.axes();
        let [r, b, l, _] = self.refn;
        let v = self.v[r];
        let back = self.x[b] - self.x[r];
        // a turn to the right swings the back node to the left
        let yb = (self.v[b] - v).dot(left) / back.length().max(0.05);
        let side = self.x[l] - self.x[r];
        let ys = (self.v[l] - v).dot(f) / side.length().max(0.05);
        let _ = up;
        super::aids::Motion { speed: self.com_v.dot(f), side: self.com_v.dot(left), yaw_rate: if back.length() > side.length() { yb } else { ys } }
    }

    fn steering(&mut self, dt: f64, cfg: &PhysicsCfg, speed: f64) {
        let mut target = self.controls.steer.clamp(-1.0, 1.0);
        let mut rate = 3.0;
        if cfg.steering_assist {
            // less lock and slower hands at speed, as a keyboard driver needs
            let v = speed.abs();
            target *= 1.0 / (1.0 + (v / 28.0).powi(2) * 1.6);
            rate = 2.2 + 3.0 / (1.0 + v / 10.0);
        }
        let d = target - self.steer_now;
        self.steer_now += d.clamp(-rate * dt, rate * dt);
        for (h, state) in self.hydros.iter_mut() {
            let want = if h.input == "steering" || h.input == "steering_input" { self.steer_now } else { 0.0 };
            let want = want.clamp(h.in_limit.min(h.out_limit), h.out_limit.max(h.in_limit));
            let r = if want > *state { h.out_rate } else { h.in_rate } * dt * 2.0;
            *state += (want - *state).clamp(-r, r);
            // hydros set their beams' rest lengths: the steering wheel at +1 is right lock; BeamNG's hydro factor is
            // the relative length change
            if let Some(b) = self.beams.get(h.beam) {
                self.beams.set_rest(h.beam, b.rest0 * (1.0 + h.factor * *state));
            }
        }
    }

    pub fn step(&mut self, h: f64, cfg: &PhysicsCfg) {
        let n = self.x.len();
        // the wind changes slowly beside the metal: weight, wind and steady forces are held for a few steps
        let fresh = self.steady.len() != n;
        if fresh || self.steps % HOLD == 0 {
            self.steady_forces(cfg.aero);
            self.find_low(h);
        }
        self.f.copy_from_slice(&self.steady);
        self.beams_step();
        super::dampers::step(&mut self.dampers, &self.beams, &self.x, &self.v, &mut self.f, h);
        self.torsion_step(h);
        self.slides_step();
        self.pressure_step();
        self.aids_step(h, cfg);
        self.wheels_step(h, cfg);
        // contact forces from where things are now (spring-damper ground, Coulomb friction)
        self.contacts(h, cfg);
        // integrate (semi-implicit Euler)
        for i in 0..n {
            self.v[i] += self.f[i] * (self.inv_m[i] * h);
            // a safety net: nothing on a car outruns a bullet; a node that does has met a numerical spike
            let v2 = self.v[i].length_squared();
            if v2 > MAX_NODE_SPEED * MAX_NODE_SPEED {
                self.v[i] *= MAX_NODE_SPEED / v2.sqrt();
            }
            self.x[i] += self.v[i] * h;
        }
        // water, and what stands in the way (water.rs, bodies.rs)
        super::water::push(self, h);
        super::bodies::touch(self, h);
        self.time += h;
        self.steps += 1;
    }

    /// The wheel a tyre or hub node belongs to, -1 for none.
    #[inline]
    pub fn wheel_of(&self, i: usize) -> i32 {
        self.node_wheel.get(i).copied().unwrap_or(-1)
    }

    /// A tyre node carries `load` N on something and slides at `slip` m/s.
    #[inline]
    pub fn wheel_touch(&mut self, i: usize, load: f64, slip: f64) {
        let w = self.wheel_of(i);
        if w >= 0 {
            let wh = &mut self.wheels[w as usize];
            wh.contacts += 1;
            wh.load += load;
            wh.slip = wh.slip.max(slip);
        }
    }

    fn beams_step(&mut self) {
        let out = self.beams.step(&self.x, &self.v, &mut self.f);
        self.damage.energy += out.bent;
        for bi in out.broke {
            self.on_break(bi as usize);
        }
    }

    fn on_break(&mut self, bi: usize) {
        self.damage.broken += 1;
        let g = self.beams[bi].group as usize;
        if g > 0 && !self.group_broken[g] && !self.beams[bi].passive {
            self.group_broken[g] = true;
            if std::env::var_os("AUTBOT_VEH_DEBUG").is_some() {
                let b = &self.beams[bi];
                eprintln!("group {} broken by beam {}-{} {:?} force {} strength {} rest {:.3}/{:.3} len {:.3} t {:.3}", self.groups[g], b.a, b.b, b.kind, self.beams.force(bi, &self.x, &self.v), b.strength, b.rest, b.rest0, (self.x[b.b as usize]-self.x[b.a as usize]).length(), self.time);
            }
            for i in 0..self.beams.len() {
                if self.beams[i].group as usize == g && !self.beams[i].broken {
                    self.beams.snap(i);
                    self.damage.broken += 1;
                }
            }
            let name = self.groups[g].clone();
            self.damage.groups.push(name.clone());
            self.news.push(format!("broke:{name}"));
        }
        let (na, nb) = (self.beams[bi].a as usize, self.beams[bi].b as usize);
        let (wa, wb) = (self.node_wheel.get(na).copied().unwrap_or(-1), self.node_wheel.get(nb).copied().unwrap_or(-1));
        if wa >= 0 && wa == wb {
            let w = &mut self.wheels[wa as usize];
            if !w.punctured && w.def.tire_nodes.contains(&na) | w.def.tire_nodes.contains(&nb) {
                w.punctured = true;
                let name = w.def.name.clone();
                self.damage.punctured.push(name.clone());
                self.news.push(format!("puncture:{name}"));
            }
        }
        for w in self.wheels.iter_mut() {
            if !w.broken_axle && w.axle_beams.contains(&(bi as u32)) {
                w.broken_axle = true;
                self.news.push(format!("axle:{}", w.def.name));
            }
        }
    }

    fn torsion_step(&mut self, h: f64) {
        for t in self.torsion.iter_mut() {
            if t.broken || t.k <= 0.0 {
                continue;
            }
            let [a, b, c, d] = t.n.map(|i| i as usize);
            let (p1, p2, p3, p4) = (self.x[a], self.x[b], self.x[c], self.x[d]);
            // torn apart (its nodes no longer near each other): it breaks; nearly straight (no angle to speak
            // of): it pauses, as the angle's gradient is unbounded there
            let ls = [(p2 - p1).length(), (p3 - p2).length(), (p4 - p3).length()];
            if (0..3).any(|k| ls[k] > t.arms[k] * 1.6 + 0.05) {
                t.broken = true;
                continue;
            }
            let (s1, s2) = ((p2 - p1).cross(p3 - p2).length() / (ls[0] * ls[1]).max(1e-9), (p3 - p2).cross(p4 - p3).length() / (ls[1] * ls[2]).max(1e-9));
            if s1 < 0.1 || s2 < 0.1 {
                continue;
            }
            let phi = dihedral(p1, p2, p3, p4);
            let mut dphi = phi - t.rest;
            while dphi > std::f64::consts::PI {
                dphi -= std::f64::consts::TAU;
            }
            while dphi < -std::f64::consts::PI {
                dphi += std::f64::consts::TAU;
            }
            let mut rate = phi - t.last;
            while rate > std::f64::consts::PI {
                rate -= std::f64::consts::TAU;
            }
            while rate < -std::f64::consts::PI {
                rate += std::f64::consts::TAU;
            }
            t.last = phi;
            let mut torque = t.k * dphi;
            if torque.abs() > t.deform {
                t.rest += (torque.abs() - t.deform) / t.k * dphi.signum();
                torque = t.deform * dphi.signum();
            }
            if torque.abs() > t.strength {
                t.broken = true;
                continue;
            }
            let tq = -(torque + t.c * rate / h);
            let [f1, f2, f3, f4] = torsion_forces(p1, p2, p3, p4, tq);
            self.f[a] += f1;
            self.f[b] += f2;
            self.f[c] += f3;
            self.f[d] += f4;
        }
    }

    fn slides_step(&mut self) {
        for s in &self.slides {
            let p = self.x[s.node];
            // the nearest point on the rail
            let mut best = (f64::MAX, DVec3::ZERO, 0usize, 0.0);
            for k in 0..s.rail.len() - 1 {
                let (a, b) = (self.x[s.rail[k]], self.x[s.rail[k + 1]]);
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(if s.capped { 0.0 } else { -10.0 }, if s.capped { 1.0 } else { 11.0 });
                let q = a + ab * t;
                let d = (p - q).length_squared();
                if d < best.0 {
                    best = (d, q, k, t);
                }
            }
            let off = p - best.1;
            let fo = -off * s.spring.min(5.0e6);
            self.f[s.node] += fo;
            let (ia, ib) = (s.rail[best.2], s.rail[best.2 + 1]);
            self.f[ia] -= fo * (1.0 - best.3);
            self.f[ib] -= fo * best.3;
        }
    }

    fn pressure_step(&mut self) {
        for wi in 0..self.wheels.len() {
            let w = &self.wheels[wi];
            if w.punctured || w.def.pressure_psi <= 0.0 {
                continue;
            }
            // a tyre crushed flat or torn open loses its air (and its pressure would only push it apart)
            if self.steps % 16 == 0 {
                let v0 = self.tyre_volume0.get(wi).copied().unwrap_or(0.0);
                let v = tyre_volume(&self.x, &w.def.pressure_tris);
                if v0 > 0.0 && (v < v0 * 0.35 || v > v0 * 2.0) {
                    let name = w.def.name.clone();
                    self.wheels[wi].punctured = true;
                    self.damage.punctured.push(name.clone());
                    self.news.push(format!("puncture:{name}"));
                    continue;
                }
            }
            let w = &self.wheels[wi];
            let p = w.def.pressure_psi * PSI;
            for t in &w.def.pressure_tris {
                let (a, b, c) = (self.x[t[0]], self.x[t[1]], self.x[t[2]]);
                let fo = (b - a).cross(c - a) * (0.5 * p / 3.0);
                self.f[t[0]] += fo;
                self.f[t[1]] += fo;
                self.f[t[2]] += fo;
            }
        }
    }

    fn steady_forces(&mut self, aero: f64) {
        let g = DVec3::new(0.0, -self.gravity, 0.0);
        self.steady.clear();
        self.steady.extend(self.m.iter().map(|m| g * *m));
        for (f, e) in self.steady.iter_mut().zip(self.extra_force.iter()) {
            *f += *e;
        }
        self.wind(aero);
    }

    fn wind(&mut self, scale: f64) {
        let rho = self.air_density * scale;
        if rho <= 0.0 {
            return;
        }
        for t in &self.aero {
            if t.drag <= 0.0 && t.lift <= 0.0 {
                continue;
            }
            let (a, b, c) = (self.x[t.n[0]], self.x[t.n[1]], self.x[t.n[2]]);
            let an = (b - a).cross(c - a) * 0.5; // area times normal
            let area = an.length();
            if area < 1e-6 {
                continue;
            }
            let nrm = an / area;
            let vel = (self.v[t.n[0]] + self.v[t.n[1]] + self.v[t.n[2]]) / 3.0;
            let vn = vel.dot(nrm);
            // flat-plate pressure on the side facing the wind; lift from the flow along the surface
            let drag = -nrm * (0.5 * rho * area * vn * vn.abs() * t.drag * 0.01);
            let vt = vel - nrm * vn;
            let lift = -nrm * (0.5 * rho * area * vt.length_squared() * t.lift * 0.0001 * vn.signum());
            let fo = (drag + lift) / 3.0;
            for i in t.n {
                self.steady[i] += fo;
            }
        }
    }

    fn wheels_step(&mut self, h: f64, cfg: &PhysicsCfg) {
        let drive_torques = self.drivetrain.torques(&self.wheels);
        for (wi, w) in self.wheels.iter_mut().enumerate() {
            let (n1, n2) = (w.def.node1, w.def.node2);
            let a = (self.x[n2] - self.x[n1]).normalize_or_zero();
            if a == DVec3::ZERO || w.def.hub_nodes.is_empty() {
                continue;
            }
            let c = (self.x[n1] + self.x[n2]) * 0.5;
            let vc = (self.v[n1] + self.v[n2]) * 0.5;
            // spin of the hub ring about the axle
            let mut om = 0.0;
            let mut cnt = 0.0;
            // and the hub's moment of inertia about it (the tyre's is left out: a brake that stops the hub alone
            // in one step can never overshoot, however torn the tyre is)
            let mut inertia = 0.0;
            for &i in &w.def.hub_nodes {
                let r = self.x[i] - c;
                let r = r - a * r.dot(a);
                let r2 = r.length_squared();
                if r2 > 1e-6 {
                    om += (self.v[i] - vc).dot(a.cross(r)) / r2;
                    cnt += 1.0;
                    inertia += self.m[i] * r2;
                }
            }
            let omega = if cnt > 0.0 { om / cnt } else { 0.0 } * w.fwd;
            w.omega = omega;
            // a wheel torn off the car (its hub carrier no longer next to it) gets neither drive nor brakes
            if let Some(arm) = w.def.arm.or(w.def.torque_arm) {
                if (self.x[arm] - c).length() > 1.2 {
                    w.drive = 0.0;
                    w.brake = 0.0;
                    w.broken_axle = true;
                    continue;
                }
            }
            w.drive = if w.broken_axle { 0.0 } else { drive_torques.get(wi).copied().unwrap_or(0.0) };
            // brakes: torque against the spin, eased in near standstill so it does not chatter
            let ctl = &self.drivetrain.applied;
            let bt = super::aids::brake_torque(&w.def, &w.aid, w.abs_cut, ctl.handbrake, !w.def.front, cfg.brake_fade);
            w.brake = bt;
            // the torque that would stop the hub this step, no more than the brake can give: stable at any
            // brake strength and still holds a parked car on a slope
            // (loose ground holds the wheel back like a brake)
            let bt = bt + w.hold * w.def.radius;
            let brake = (-omega * inertia / h * 0.5).clamp(-bt, bt);
            let torque = (w.drive + brake) * w.fwd;
            if torque == 0.0 {
                continue;
            }
            // (only hub nodes still about where a hub's rim should be: a wheel torn apart in a crash gets none)
            let hr = w.def.hub_radius.max(0.05);
            let (rmin2, rmax2) = ((hr * 0.4).powi(2), (hr * 2.5).powi(2));
            let ok = w.def.hub_nodes.iter().filter(|&&i| { let r = self.x[i] - c; let r2 = (r - a * r.dot(a)).length_squared(); r2 > rmin2 && r2 < rmax2 }).count();
            if ok * 2 < w.def.hub_nodes.len() {
                continue;
            }
            let k = torque / ok as f64;
            for &i in &w.def.hub_nodes {
                let r = self.x[i] - c;
                let r = r - a * r.dot(a);
                let r2 = r.length_squared();
                if r2 > rmin2 && r2 < rmax2 {
                    self.f[i] += a.cross(r) * (k / r2);
                }
            }
            // Every torque pushes back somewhere. The brake's reaction goes through the caliper into the hub
            // carrier; the drive's into what holds the differential (the housing between `torqueCoupling` and
            // `torqueArm`), not into the hub: a halfshaft only turns it.
            let mut react = |t: f64, arm: Option<usize>, from: [usize; 2]| {
                let Some(arm) = arm.filter(|_| t != 0.0) else { return };
                let r = self.x[arm] - (self.x[from[0]] + self.x[from[1]]) * 0.5;
                let r = r - a * r.dot(a);
                let r2 = r.length_squared();
                if r2 > 0.0025 {
                    let fa = a.cross(r) * (-t / r2);
                    self.f[arm] += fa;
                    self.f[from[0]] -= fa * 0.5;
                    self.f[from[1]] -= fa * 0.5;
                }
            };
            react(brake * w.fwd, w.def.arm.or(w.def.torque_arm), [n1, n2]);
            match (w.def.torque_coupling, w.def.torque_arm.filter(|x| Some(*x) != w.def.arm)) {
                (Some(c), Some(t)) if c != t => react(w.drive * w.fwd, Some(t), [c, c]),
                (_, t) => react(w.drive * w.fwd, t.or(w.def.arm), [n1, n2]),
            }
            let _ = (h, cfg);
        }
    }

    fn contacts(&mut self, h: f64, cfg: &PhysicsCfg) {
        let mu_g = cfg.ground_friction * cfg.grip;
        for w in self.wheels.iter_mut() {
            w.contacts = 0;
            w.load = 0.0;
            w.slip = 0.0;
            w.hold = 0.0;
        }
        for k in 0..self.low.len() {
            let i = self.low[k] as usize;
            let p = self.x[i];
            let (gh, gn) = self.ground.at(p.x, p.z);
            if gh > p.y {
                let nrm = gn.normalize();
                self.contact(i, nrm, (gh - p.y) * nrm.y, h, mu_g);
            }
        }
    }

    /// The nodes that may meet the ground in the next steps: a node only gets there by its own speed, up a
    /// slope of 56 degrees at most. (One that is missed is caught a few milliseconds later, a little deeper.)
    fn find_low(&mut self, h: f64) {
        self.low.clear();
        let t = HOLD as f64 * h * 1.5;
        for i in 0..self.x.len() {
            let p = self.x[i];
            if self.collide[i] && p.y - self.ground.at(p.x, p.z).0 < 0.12 + t * (self.v[i].y.abs() + 1.5 * self.v[i].x.hypot(self.v[i].z)) {
                self.low.push(i as u32);
            }
        }
    }

    /// Contact of node `i` with a surface (normal `nrm`, `depth` into it), as forces: a spring and damper
    /// tuned to the node's inertia (so light tyre nodes and heavy chassis nodes are both steady at the step
    /// rate), and Coulomb friction up to mu times the normal force, static (a stiff damper) below that.
    /// Nodes far inside are pushed out at once so a fast crash cannot tunnel.
    #[inline]
    fn contact(&mut self, i: usize, nrm: DVec3, depth: f64, h: f64, mu_surface: f64) {
        let m = 1.0 / self.inv_m[i];
        let w0 = 0.35 / h; // contact frequency, rad/s
        let mut v = self.v[i];
        if depth > 0.06 {
            // too deep: stop it going further in (moving it out at once would stretch its beams and fling it)
            let vn = v.dot(nrm);
            if vn < 0.0 {
                v -= nrm * vn;
                self.v[i] = v;
            }
        }
        let d = depth.min(0.06);
        let vn = v.dot(nrm);
        let fnorm = (m * w0 * w0 * d - 2.0 * 0.6 * m * w0 * vn).max(0.0);
        // forces already pushing the node along the surface count against the friction too
        let ft_ext = self.f[i] - nrm * self.f[i].dot(nrm);
        let vt = v - nrm * vn;
        let vts = vt.length();
        // a tyre holds by its own law; metal and plastic slide as BeamNG's nodes do
        let ground = self.ground.grip(self.x[i].x, self.x[i].z);
        let w = self.node_wheel[i];
        let mu = mu_surface
            * match self.wheels.get(w as usize).filter(|_| w >= 0) {
                Some(wh) => wh.law.mu(self.fric[i], self.sfric[i], fnorm, vts, ground),
                None => ground.peak.max(0.4) * if vts < 0.3 { self.fric[i] } else { self.sfric[i] + (self.fric[i] - self.sfric[i]) * (-(vts - 0.3) / 1.5).exp() },
            };
        let roll = ground.roll;
        let cap = mu * fnorm;
        // the friction that would stop the sliding this step and cancel the push along the surface
        let want = -vt * (m / h * 0.5) - ft_ext;
        let wl = want.length();
        let ft = if wl <= cap || wl < 1e-12 { want } else { want * (cap / wl) };
        self.f[i] += nrm * fnorm + ft;
        if w >= 0 {
            let wh = &mut self.wheels[w as usize];
            wh.contacts += 1;
            wh.load += fnorm;
            wh.hold += fnorm * roll;
            wh.slip = wh.slip.max(vts);
        }
    }

    /// Give the vehicle its shape back: every beam to its built length, nodes to their built places round the
    /// current position and heading, nothing broken.
    pub fn repair(&mut self, origin: DVec3, yaw: f64) {
        for (i, p) in self.spawn_local.iter().enumerate() {
            self.x[i] = to_site(*p, yaw, origin);
            self.v[i] = DVec3::ZERO;
        }
        for b in self.beams.iter_mut() {
            b.rest = b.rest0;
            b.broken = false;
        }
        self.dampers.iter_mut().for_each(|d| d.force = 0.0);
        for g in self.group_broken.iter_mut() {
            *g = false;
        }
        for t in self.torsion.iter_mut() {
            t.broken = false;
        }
        for w in self.wheels.iter_mut() {
            w.punctured = false;
            w.broken_axle = false;
            w.aid = Default::default();
        }
        for (t, k) in self.aero.iter_mut().zip(&self.aero0) {
            (t.drag, t.lift) = *k;
        }
        self.drivetrain.repair();
        self.deform.reset();
        self.strays.clear();
        self.damage = Damage::default();
        self.flood.dry_out();
        self.update_com();
    }

    /// Count of bent beams (rest length more than 1 % off).
    pub fn deformed(&self) -> usize {
        self.beams.iter().filter(|b| !b.broken && b.kind != BeamKind::Hydro && (b.rest - b.rest0).abs() > b.rest0 * 0.01).count()
    }

    pub fn translate(&mut self, d: DVec3) {
        for p in self.x.iter_mut() {
            *p += d;
        }
        self.update_com();
    }

    /// Nodes with very little mass on stiff beams were made heavier for stability: report how many.
    pub fn report(&self) -> String {
format!("{} nodes, {} beams, {:.0} kg, {} nodes with softened beams", self.x.len(), self.beams.len(), self.mass, self.stabilised)
    }
}

/// Volume enclosed by a closed, outward-facing triangle surface.
fn tyre_volume(x: &[DVec3], tris: &[[usize; 3]]) -> f64 {
    if tris.is_empty() {
        return 0.0;
    }
    let o = x[tris[0][0]];
    tris.iter().map(|t| (x[t[0]] - o).dot((x[t[1]] - o).cross(x[t[2]] - o))).sum::<f64>() / 6.0
}

/// Dihedral angle of the chain p1-p2-p3-p4 about p2-p3.
pub fn dihedral(p1: DVec3, p2: DVec3, p3: DVec3, p4: DVec3) -> f64 {
    let b1 = p2 - p1;
    let b2 = p3 - p2;
    let b3 = p4 - p3;
    let n1 = b1.cross(b2);
    let n2 = b2.cross(b3);
    let m1 = n1.cross(b2.normalize_or_zero());
    n1.dot(n2).atan2(m1.dot(n2)) * -1.0 + 0.0
}

/// Forces on the four nodes of a torsion bar that turn its dihedral angle (as `dihedral` measures it) by a
/// torque `tq` (positive increases the angle). They sum to zero and have no net moment.
pub fn torsion_forces(p1: DVec3, p2: DVec3, p3: DVec3, p4: DVec3, tq: f64) -> [DVec3; 4] {
    let b1 = p2 - p1;
    let b2 = p3 - p2;
    let b3 = p4 - p3;
    let n1 = b1.cross(b2);
    let n2 = b2.cross(b3);
    let (l2, n1s, n2s) = (b2.length(), n1.length_squared(), n2.length_squared());
    if l2 < 1e-6 || n1s < 1e-12 || n2s < 1e-12 {
        return [DVec3::ZERO; 4];
    }
    // gradient of the dihedral angle (Blondel and Karplus), scaled by the torque
    let g1 = -n1 * (l2 / n1s);
    let g4 = n2 * (l2 / n2s);
    let b12 = b1.dot(b2) / (l2 * l2);
    let b32 = b3.dot(b2) / (l2 * l2);
    let g2 = g1 * (-b12 - 1.0) + g4 * b32;
    let g3 = g4 * (-b32 - 1.0) + g1 * b12;
    let sgn = DIHEDRAL_SIGN;
    [g1 * (tq * sgn), g2 * (tq * sgn), g3 * (tq * sgn), g4 * (tq * sgn)]
}

const DIHEDRAL_SIGN: f64 = -1.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torsion_forces_turn_the_angle() {
        let p = [DVec3::new(1.0, 0.1, 0.0), DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.3, 1.0, 1.2)];
        let phi0 = dihedral(p[0], p[1], p[2], p[3]);
        let f = torsion_forces(p[0], p[1], p[2], p[3], 1.0);
        let sum: DVec3 = f.iter().copied().sum();
        assert!(sum.length() < 1e-9, "forces sum to {sum}");
        // moving along the forces must increase the angle (positive torque)
        let e = 1e-5;
        let q: Vec<DVec3> = (0..4).map(|i| p[i] + f[i] * e).collect();
        let phi1 = dihedral(q[0], q[1], q[2], q[3]);
        assert!(phi1 > phi0, "angle went from {phi0} to {phi1}");
        // compare with the numerical gradient of the angle
        for i in 0..4 {
            for k in 0..3 {
                let mut q = p;
                let mut dv = DVec3::ZERO;
                dv[k] = 1e-7;
                q[i] += dv;
                let num = (dihedral(q[0], q[1], q[2], q[3]) - phi0) / 1e-7;
                println!("node {i} axis {k}: numeric {num:.5} analytic {:.5}", f[i][k]);
            }
        }
        // and by the work done: dphi * torque = sum f . dx
        let work: f64 = (0..4).map(|i| f[i].dot(f[i] * e)).sum();
        assert!(((phi1 - phi0) - work).abs() < work * 0.05, "dphi {} vs work {}", phi1 - phi0, work);
    }

    /// What each part of a step costs, with a real car standing still:
    /// `AUTBOT_TEST_MOD=mod.zip cargo test --release step_cost_real_mod -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn step_cost_real_mod() {
        let path = std::env::var("AUTBOT_TEST_MOD").expect("set AUTBOT_TEST_MOD");
        let mut v = super::super::vfs::Vfs::default();
        v.mount(std::path::Path::new(&path)).unwrap();
        let d = super::super::assemble::assemble(&v, &v.models()[0].clone(), &Default::default()).unwrap();
        let cfg = PhysicsCfg::default();
        let mut s = Sim::new(&d, DVec3::ZERO, 0.0, &cfg);
        let low = s.x.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        s.translate(DVec3::new(0.0, 0.05 - low, 0.0));
        s.ground = Ground::build(0.0, 0.0, 0.5, 100, &|_, _| 0.0);
        for _ in 0..30 {
            s.advance(1.0 / 60.0, &cfg);
        }
        let h = 1.0 / 2000.0;
        println!("{}; {} wheels, {} pressure triangles, {} torsion bars, {} slides, {} aero triangles", s.report(), s.wheels.len(), s.wheels.iter().map(|w| w.def.pressure_tris.len()).sum::<usize>(), s.torsion.len(), s.slides.len(), s.aero.iter().filter(|t| t.drag > 0.0 || t.lift > 0.0).count());
        let mut time = |name: &str, f: &mut dyn FnMut(&mut Sim)| {
            let best = (0..5)
                .map(|_| {
                    let t = std::time::Instant::now();
                    for _ in 0..200 {
                        f(&mut s);
                    }
                    t.elapsed().as_secs_f64() * 1e6 / 200.0
                })
                .fold(f64::MAX, f64::min);
            println!("{name:10} {best:7.2} us a step, {:.3} ms for a frame at 60", best * RATE / 60.0 / 1000.0);
        };
        time("whole", &mut |s| s.step(h, &cfg));
        time("beams", &mut |s| s.beams_step());
        time("dampers", &mut |s| super::super::dampers::step(&mut s.dampers, &s.beams, &s.x, &s.v, &mut s.f, h));
        time("torsion", &mut |s| s.torsion_step(h));
        time("slides", &mut |s| s.slides_step());
        time("pressure", &mut |s| s.pressure_step());
        time("steady", &mut |s| s.steady_forces(1.0));
        time("aids", &mut |s| s.aids_step(h, &cfg));
        time("wheels", &mut |s| s.wheels_step(h, &cfg));
        time("contacts", &mut |s| s.contacts(h, &cfg));
        time("near", &mut |s| super::super::bodies::touch(s, h));
    }
}
