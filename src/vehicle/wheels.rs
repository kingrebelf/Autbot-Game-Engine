//! Generating wheels from `pressureWheels` rows: a hub (two rings of nodes round the axle) and, unless
//! `hasTire` is false, a tyre (two rings of tread nodes) held to the hub by sidewall beams and blown up by
//! air pressure pushing on its triangles. Option names follow BeamNG's (`radius`, `tireWidth`,
//! `hubRadius`, `hubWidth`, `numRays`, `wheelOffset`, `pressurePSI`, `wheelSideBeamSpring`, ...).
//!
//! When a mod leans on a stock tyre that is not mounted, the tyre's size is read from the part's name
//! (`tire_F_245_35_19_sport`) and a generic radial tyre of that size is built.

use super::assemble::TireHint;
use super::def::*;
use super::jbeam::num;
use glam::DVec3;
use serde_json::{Map, Value};
use std::collections::HashMap;

fn f(m: &Map<String, Value>, k: &str, d: f64) -> f64 {
    m.get(k).and_then(num).filter(|x| x.is_finite() && *x < 1.0e30).unwrap_or(d)
}
fn fo(m: &Map<String, Value>, k: &str) -> Option<f64> {
    m.get(k).and_then(num).filter(|x| x.is_finite() && *x < 1.0e30)
}
fn s(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}
fn bo(m: &Map<String, Value>, k: &str) -> Option<bool> {
    match m.get(k) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Number(n)) => Some(n.as_f64().unwrap_or(0.0) != 0.0),
        _ => None,
    }
}

/// A coefficient: a number, or nothing (`""`, `false` and FLT_MAX clear an option in jbeam).
fn coef(m: &Map<String, Value>, k: &str) -> Option<f64> {
    m.get(k).filter(|v| !v.is_boolean()).and_then(num).filter(|x| x.is_finite() && x.abs() < 1.0e30)
}

struct BeamP {
    spring: f64,
    damp: f64,
    deform: f64,
    strength: f64,
    spring_exp: f64,
    damp_exp: f64,
}

fn beam_p(m: &Map<String, Value>, pre: &str, d: (f64, f64, f64, f64)) -> BeamP {
    let spring = f(m, &format!("{pre}Spring"), d.0);
    let damp = f(m, &format!("{pre}Damp"), d.1);
    BeamP {
        spring,
        damp,
        deform: f(m, &format!("{pre}Deform"), d.2),
        strength: f(m, &format!("{pre}Strength"), d.3),
        spring_exp: f(m, &format!("{pre}SpringExpansion"), spring),
        damp_exp: f(m, &format!("{pre}DampExpansion"), damp),
    }
}

fn beam(a: usize, b: usize, p: &BeamP, group: &str) -> BeamDef {
    let aniso = p.spring_exp != p.spring || p.damp_exp != p.damp;
    BeamDef {
        a,
        b,
        kind: if aniso { BeamKind::Anisotropic } else { BeamKind::Normal },
        spring: p.spring,
        damp: p.damp,
        deform: p.deform,
        strength: p.strength,
        damp_rebound: p.damp,
        spring_expansion: p.spring_exp,
        damp_expansion: p.damp_exp,
        name: group.to_string(),
        ..Default::default()
    }
}

pub fn build(d: &mut VehicleDef, rows: &[Map<String, Value>], node_ix: &HashMap<String, usize>, hint: Option<&TireHint>) {
    let mut used_hint = false;
    for r in rows {
        let name = s(r, "name");
        let (Some(&n1), Some(&n2)) = (node_ix.get(&s(r, "node1")), node_ix.get(&s(r, "node2"))) else {
            if !name.is_empty() {
                d.warnings.push(format!("wheel {name}: axle nodes {} / {} not found", s(r, "node1"), s(r, "node2")));
            }
            continue;
        };
        let p1 = d.nodes[n1].pos;
        let p2 = d.nodes[n2].pos;
        let axle = (p2 - p1).length();
        if axle < 1e-4 {
            continue;
        }
        let a = (p2 - p1) / axle;
        let mut has_tire = bo(r, "hasTire").unwrap_or(true);
        let mut radius = fo(r, "radius");
        let mut tire_w = fo(r, "tireWidth");
        let mut generic = false;
        let mut rim_r = None;
        // the tyre part is missing: build one of the size its name gives
        if let Some(h) = hint {
            let front = name.starts_with('F');
            let pick = h.sizes.iter().find(|x| (front && x.0.contains("_F")) || (!front && x.0.contains("_R"))).or(h.sizes.first());
            if let Some((_, w, side, rim, _)) = pick {
                if radius.is_none() || !has_tire {
                    radius = Some(rim * 0.5 + side);
                    tire_w = Some(*w);
                    rim_r = Some(rim * 0.5 + 0.025);
                    has_tire = true;
                    generic = true;
                    used_hint = true;
                }
            }
        }
        let mut hub_r = f(r, "hubRadius", radius.unwrap_or(0.35) * 0.65);
        // a tyre for another rim size: the rim that carries it is of that size
        if let Some(x) = rim_r.filter(|x| (x - hub_r).abs() > 0.02) {
            hub_r = x;
        }
        let radius = radius.unwrap_or(hub_r / 0.65).max(hub_r + 0.02);
        let hub_w = f(r, "hubWidth", axle);
        let tire_w = tire_w.unwrap_or(hub_w);
        let rays = (f(r, "numRays", 10.0) as usize).clamp(4, 64);
        let center = (p1 + p2) * 0.5 + a * f(r, "wheelOffset", 0.0);
        // a direction across the axle: "up" in the vehicle frame unless the axle is vertical
        let refv = if a.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
        let u = (refv - a * refv.dot(a)).normalize();
        let v = a.cross(u);
        let at = |k: f64, rad: f64, side: f64| center + (u * k.cos() + v * k.sin()) * rad + a * side;
        let step = std::f64::consts::TAU / rays as f64;
        let wi = d.wheels.len();
        let hub_group = s(r, "hubGroup");
        let tire_group = s(r, "group");
        let hub_mass = fo(r, "hubWeight").map(|w| w / (2 * rays) as f64).unwrap_or(f(r, "hubNodeWeight", 0.5));
        let tire_mass = if generic {
            // a 245/40 R18 tyre weighs about 10 kg; others by their size
            (10.0 * (tire_w.max(0.12) / 0.245) * (radius / 0.327).powi(2)) / (2 * rays) as f64
        } else {
            fo(r, "tireWeight").map(|w| w / (2 * rays) as f64).unwrap_or(f(r, "nodeWeight", 0.3))
        };
        let hub_fr = f(r, "hubFrictionCoef", 0.5);
        let mut fr = f(r, "frictionCoef", 1.0);
        let mut sfr = f(r, "slidingFrictionCoef", fr * 0.8);
        if generic {
            let sport = hint.map(|h| h.sizes.iter().any(|x| x.4 == "sport" || x.4 == "race")).unwrap_or(false);
            fr = if sport { 1.12 } else { 1.0 };
            sfr = fr * 0.82;
        }
        let collision = bo(r, "collision").unwrap_or(true);
        let mut node = |d: &mut VehicleDef, p: DVec3, m: f64, fric: f64, sfric: f64, g: &str, tire: bool| -> usize {
            d.nodes.push(NodeDef {
                id: format!("{name}_{}{}", if tire { "t" } else { "h" }, d.nodes.len()),
                pos: p,
                mass: m.max(0.05),
                friction: fric,
                sliding_friction: sfric,
                collision,
                self_collision: false,
                static_collision: true,
                groups: if g.is_empty() { vec![] } else { vec![g.to_string()] },
                tire,
                wheel: Some(wi),
            });
            d.nodes.len() - 1
        };
        let mut ha = vec![];
        let mut hb = vec![];
        for i in 0..rays {
            let k = i as f64 * step;
            ha.push(node(d, at(k, hub_r, -hub_w * 0.5), hub_mass, hub_fr, hub_fr, &hub_group, false));
            hb.push(node(d, at(k + step * 0.5, hub_r, hub_w * 0.5), hub_mass, hub_fr, hub_fr, &hub_group, false));
        }
        let hub_side = beam_p(r, "hubSideBeam", (1.0e6, 10.0, 1.0e5, 2.0e5));
        let hub_tread = beam_p(r, "hubTreadBeam", (1.0e6, 10.0, 1.0e5, 2.0e5));
        let hub_peri = beam_p(r, "hubPeripheryBeam", (1.0e6, 10.0, 1.0e5, 2.0e5));
        let hub_reinf = beam_p(r, "hubReinfBeam", (hub_side.spring, hub_side.damp, hub_side.deform, hub_side.strength));
        let hdef = (f(r, "hubBeamDeform", hub_side.deform), f(r, "hubBeamStrength", hub_side.strength));
        let mut push = |d: &mut VehicleDef, x: usize, y: usize, p: &BeamP, g: &str| {
            let mut bd = beam(x, y, p, g);
            if g.starts_with("hub") {
                bd.deform = bd.deform.max(hdef.0);
                bd.strength = bd.strength.max(hdef.1);
            }
            d.beams.push(bd);
        };
        // n1 is one end of the axle, n2 the other: each hub side is braced to both
        let (near_a, near_b) = (n1, n2);
        for i in 0..rays {
            let j = (i + 1) % rays;
            let pj = (i + rays - 1) % rays;
            push(d, ha[i], near_a, &hub_side, "hub");
            push(d, ha[i], near_b, &hub_reinf, "hub");
            push(d, hb[i], near_b, &hub_side, "hub");
            push(d, hb[i], near_a, &hub_reinf, "hub");
            push(d, ha[i], ha[j], &hub_peri, "hub");
            push(d, hb[i], hb[j], &hub_peri, "hub");
            push(d, ha[i], hb[i], &hub_tread, "hub");
            push(d, ha[i], hb[pj], &hub_tread, "hub");
        }
        let mut ta = vec![];
        let mut tb = vec![];
        let mut tris = vec![];
        if has_tire {
            for i in 0..rays {
                let k = i as f64 * step;
                ta.push(node(d, at(k, radius, -tire_w * 0.5), tire_mass, fr, sfr, &tire_group, true));
                tb.push(node(d, at(k + step * 0.5, radius, tire_w * 0.5), tire_mass, fr, sfr, &tire_group, true));
            }
            // generic radial tyre: soft sidewalls that resist stretching more than squashing, the air does the rest
            let side = beam_p(r, "wheelSideBeam", (if generic { 2.0e4 } else { 0.0 }, if generic { 25.0 } else { 0.0 }, 1.0e6, 1.0e7));
            let side = BeamP { spring_exp: if generic { 1.0e5 } else { side.spring_exp }, ..side };
            let tread = beam_p(r, "wheelTreadBeam", (3.0e5, 30.0, 1.0e6, 1.0e7));
            let peri = beam_p(r, "wheelPeripheryBeam", (3.0e5, 30.0, 1.0e6, 1.0e7));
            let reinf = beam_p(r, "wheelReinfBeam", (if generic { 4.0e4 } else { 0.0 }, if generic { 20.0 } else { 0.0 }, 1.0e6, 1.0e7));
            // the diagonal sidewall beams carry the drive and brake torque from rim to tread
            let side_reinf = beam_p(r, "wheelSideReinfBeam", (if generic { 1.2e5 } else { side.spring * 0.5 }, if generic { 30.0 } else { side.damp }, 1.0e6, 1.0e7));
            for i in 0..rays {
                let j = (i + 1) % rays;
                let pj = (i + rays - 1) % rays;
                // sidewalls: hub ring to tread ring, straight and diagonal both ways (carries the drive torque)
                push(d, ha[i], ta[i], &side, "tire");
                push(d, ha[i], ta[j], &side_reinf, "tire");
                push(d, ha[i], ta[pj], &side_reinf, "tire");
                push(d, hb[i], tb[i], &side, "tire");
                push(d, hb[i], tb[j], &side_reinf, "tire");
                push(d, hb[i], tb[pj], &side_reinf, "tire");
                // across the tread, round it, and corner to corner
                push(d, ta[i], tb[i], &tread, "tire");
                push(d, ta[i], tb[pj], &tread, "tire");
                push(d, ta[i], ta[j], &peri, "tire");
                push(d, tb[i], tb[j], &peri, "tire");
                if reinf.spring > 0.0 {
                    push(d, ha[i], tb[i], &reinf, "tire");
                    push(d, hb[i], ta[j], &reinf, "tire");
                }
                // the air: sidewall bands and the tread, wound so their normals face out of the tyre
                tris.push([ha[i], ta[j], ta[i]]);
                tris.push([ha[i], ha[j], ta[j]]);
                tris.push([hb[i], tb[i], tb[j]]);
                tris.push([hb[i], tb[j], hb[j]]);
                tris.push([ta[i], ta[j], tb[i]]);
                tris.push([tb[i], ta[j], tb[j]]);
            }
            // close the air space along the rim
            for i in 0..rays {
                let j = (i + 1) % rays;
                tris.push([ha[i], hb[i], ha[j]]);
                tris.push([hb[i], hb[j], ha[j]]);
            }
            // wind every triangle so its normal faces away from the air: away from the torus' core circle
            // (half way between rim and tread), so the closed surface makes the pressure force conservative
            let core = (radius + hub_r) * 0.5;
            for t in tris.iter_mut() {
                let (x, y, z) = (d.nodes[t[0]].pos, d.nodes[t[1]].pos, d.nodes[t[2]].pos);
                let c = (x + y + z) / 3.0;
                let rel = c - center;
                let radial = rel - a * rel.dot(a);
                let core_pt = center + radial.normalize_or_zero() * core;
                let n = (y - x).cross(z - x);
                if n.dot(c - core_pt) < 0.0 {
                    t.swap(1, 2);
                }
            }
        }
        let arm = node_ix.get(&s(r, "nodeArm")).copied();
        d.wheels.push(WheelDef {
            name: name.clone(),
            node1: n1,
            node2: n2,
            arm,
            torque_arm: node_ix.get(&s(r, "torqueArm")).copied().or(arm),
            torque_coupling: node_ix.get(&s(r, "torqueCoupling")).copied(),
            dir: f(r, "wheelDir", 1.0).signum(),
            radius: if has_tire { radius } else { hub_r },
            width: tire_w,
            hub_radius: hub_r,
            hub_nodes: ha.iter().chain(hb.iter()).copied().collect(),
            tire_nodes: ta.iter().chain(tb.iter()).copied().collect(),
            brake_torque: f(r, "brakeTorque", 0.0),
            parking_torque: f(r, "parkingTorque", 0.0),
            pressure_psi: if has_tire { f(r, "pressurePSI", 30.0) } else { 0.0 },
            has_tire,
            pressure_tris: tris,
            axle_beams: match r.get("axleBeams") {
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                _ => vec![],
            },
            speedo: bo(r, "speedo").unwrap_or(true),
            brake: super::aids::BrakeDef::parse(r),
            tire: TireCoefs {
                stribeck_vel_mult: coef(r, "stribeckVelMult"),
                stribeck_exponent: coef(r, "stribeckExponent"),
                tread: coef(r, "treadCoef"),
                softness: coef(r, "softnessCoef"),
                no_load: coef(r, "noLoadCoef"),
                load_slope: coef(r, "loadSensitivitySlope"),
                full_load: coef(r, "fullLoadCoef"),
            },
            front: false,
            right: center.x < 0.0,
        });
    }
    d.sides();
    if used_hint {
        d.substitutes.push("tyres: the stock tyre parts are not in the mod, so generic radial tyres of the sizes in their names were built".into());
    }
}
