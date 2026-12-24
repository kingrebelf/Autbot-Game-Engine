//! What breaks when the body does: beams name a `deformGroup`, which fires when one of them breaks or changes
//! length by its `deformationTriggerRatio`, and devices name a `breakTriggerBeam` that snaps them. A fired group
//! holes the radiator or the oil pan, kills a turbocharger, bends a driveshaft, cracks glass, puts out a lamp.
//!
//! Read once a frame ([`Deform::scan`], from `Sim::frame_begin`); flex.rs and lights.rs ask [`Deform::fired`].

use super::def::VehicleDef;
use super::drivetrain::Drivetrain;
use super::sim::Beam;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum Effect {
    Radiator,
    OilPan,
    Turbo,
    Supercharger,
    /// the engine takes a knock: it runs rougher
    Engine,
    /// a shaft or differential is bent and drags
    Bend(String),
}

struct Group {
    name: String,
    fired: bool,
    effects: Vec<Effect>,
}

/// A beam that belongs to one or more deform groups.
struct Watch {
    beam: u32,
    ratio: f32,
    groups: Vec<u16>,
}

enum Snap {
    Device(String),
    Tank,
    Engine,
}

#[derive(Default)]
pub struct Deform {
    watch: Vec<Watch>,
    groups: Vec<Group>,
    /// beams whose breaking cuts a device
    snaps: Vec<(u32, usize)>,
    kinds: Vec<(Snap, bool)>,
    /// for each triangle, the beams along its edges
    edges: Vec<(u32, u32)>,
    torn: Vec<bool>,
    seen_broken: usize,
    /// counts firings and repairs, so that a drawn copy knows when to look again
    pub version: u32,
}

/// Group names of a device option: a word or a list.
fn names(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()).map(String::from).collect(),
        _ => vec![],
    }
}

impl Deform {
    pub fn new(d: &VehicleDef) -> Deform {
        let mut s = Deform::default();
        let mut ix: HashMap<String, usize> = HashMap::new();
        for (i, b) in d.beams.iter().enumerate() {
            if b.deform_group.is_empty() {
                continue;
            }
            let gs = b.deform_group.split(',').map(|g| {
                *ix.entry(g.to_string()).or_insert_with(|| {
                    s.groups.push(Group { name: g.to_string(), fired: false, effects: vec![] });
                    s.groups.len() - 1
                }) as u16
            });
            let gs: Vec<u16> = gs.collect();
            s.watch.push(Watch { beam: i as u32, ratio: b.deform_ratio as f32, groups: gs });
        }
        for dev in &d.devices {
            let mut add = |key: &str, e: Effect| {
                for n in names(dev.data.get(key)) {
                    if let Some(&g) = ix.get(&n) {
                        if !s.groups[g].effects.contains(&e) {
                            s.groups[g].effects.push(e.clone());
                        }
                    }
                }
            };
            if dev.kind == "combustionEngine" {
                add("deformGroups_radiator", Effect::Radiator);
                add("deformGroups_oilPan", Effect::OilPan);
                add("deformGroups_oilpan", Effect::OilPan);
                add("deformGroups_turbo", Effect::Turbo);
                add("deformGroups_supercharger", Effect::Supercharger);
                add("deformGroups", Effect::Engine);
            } else {
                add("deformGroups", Effect::Bend(dev.name.clone()));
            }
        }
        let mut snap = |beams: Vec<String>, k: Snap| {
            if beams.is_empty() {
                return;
            }
            let id = s.kinds.len();
            for (i, b) in d.beams.iter().enumerate() {
                if !b.name.is_empty() && beams.contains(&b.name) {
                    s.snaps.push((i as u32, id));
                }
            }
            s.kinds.push((k, false));
        };
        for dev in &d.devices {
            snap(names(dev.data.get("breakTriggerBeam")), if dev.kind == "combustionEngine" { Snap::Engine } else { Snap::Device(dev.name.clone()) });
        }
        for r in d.sections.get("energyStorage").and_then(Value::as_array).into_iter().flatten() {
            if r["type"].as_str() == Some("fuelTank") {
                snap(names(d.sections.get(r["name"].as_str().unwrap_or("")).and_then(|t| t.get("breakTriggerBeam"))), Snap::Tank);
            }
        }
        // triangles tear when a beam along one of their edges breaks
        let mut edge: HashMap<(usize, usize), Vec<u32>> = HashMap::new();
        for (ti, t) in d.triangles.iter().enumerate() {
            for (a, b) in [(t.n[0], t.n[1]), (t.n[1], t.n[2]), (t.n[2], t.n[0])] {
                edge.entry((a.min(b), a.max(b))).or_default().push(ti as u32);
            }
        }
        for (i, b) in d.beams.iter().enumerate() {
            if !b.disable_triangle_breaking && b.strength < 1.0e30 {
                for &t in edge.get(&(b.a.min(b.b), b.a.max(b.b))).into_iter().flatten() {
                    s.edges.push((i as u32, t));
                }
            }
        }
        s.torn = vec![false; d.triangles.len()];
        s
    }

    /// Has a deform group fired?
    pub fn fired(&self, group: &str) -> bool {
        !group.is_empty() && self.groups.iter().any(|g| g.fired && group.split(',').any(|n| n == g.name))
    }

    pub fn fired_list(&self) -> Vec<String> {
        self.groups.iter().filter(|g| g.fired).map(|g| g.name.clone()).collect()
    }

    /// Once a frame: fire what has bent or broken since. `mechanical`: damage reaches the engine and the shafts.
    pub fn scan(&mut self, beams: &[Beam], broken: usize, dt: &mut Drivetrain, tris: &mut [super::def::TriangleDef], news: &mut Vec<String>, mechanical: bool) {
        let mut hit: Vec<u16> = vec![];
        for w in &self.watch {
            let Some(b) = beams.get(w.beam as usize) else { continue };
            if b.broken || (b.kind != super::def::BeamKind::Hydro && (b.rest - b.rest0).abs() > w.ratio as f64 * b.rest0) {
                hit.extend(w.groups.iter().copied().filter(|g| !self.groups[*g as usize].fired));
            }
        }
        for g in hit {
            let g = &mut self.groups[g as usize];
            if g.fired {
                continue;
            }
            g.fired = true;
            self.version += 1;
            news.push(format!("deform:{}", g.name));
            if !mechanical {
                continue;
            }
            for e in &g.effects {
                match e {
                    Effect::Bend(n) => dt.bend_device(n),
                    _ => {
                        let Some(en) = dt.engine.as_mut() else { continue };
                        match e {
                            Effect::Radiator => en.thermal.radiator_leak = true,
                            Effect::OilPan => en.thermal.oil_leak = true,
                            Effect::Turbo => if let Some(t) = en.turbo.as_mut() { t.broken = true },
                            Effect::Supercharger => en.sc = None,
                            _ => en.damage.knocks += 0.5,
                        }
                    }
                }
            }
        }
        if broken == self.seen_broken {
            return;
        }
        self.seen_broken = broken;
        for &(b, t) in &self.edges {
            if !self.torn[t as usize] && beams[b as usize].broken {
                self.torn[t as usize] = true;
                if let Some(t) = tris.get_mut(t as usize) {
                    (t.drag, t.lift) = (0.0, 0.0);
                }
            }
        }
        for &(b, k) in &self.snaps {
            if self.kinds[k].1 || !beams[b as usize].broken {
                continue;
            }
            self.kinds[k].1 = true;
            if !mechanical {
                continue;
            }
            match &self.kinds[k].0 {
                Snap::Device(n) => {
                    if dt.break_device(n) {
                        news.push(format!("shaft:{n}"));
                    }
                }
                Snap::Tank => {
                    if let Some(e) = dt.engine.as_mut() {
                        e.tank_leak = true;
                        news.push("leak:fuel".into());
                    }
                }
                Snap::Engine => {
                    if let Some(e) = dt.engine.as_mut() {
                        e.ignition = false;
                        news.push("engine:torn_out".into());
                    }
                }
            }
        }
    }

    /// Whole again.
    pub fn reset(&mut self) {
        self.groups.iter_mut().for_each(|g| g.fired = false);
        self.kinds.iter_mut().for_each(|k| k.1 = false);
        self.torn.iter_mut().for_each(|t| *t = false);
        self.seen_broken = 0;
        self.version += 1;
    }
}
