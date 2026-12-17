//! Making an assembled vehicle whole when parts are missing: loose pieces get mounted to the body, and a
//! drivetrain with a hole in it (a stock gearbox or transfer case not in the mod) gets a stand-in.

use super::def::*;
use serde_json::json;

pub fn run(d: &mut VehicleDef) {
    mount_loose(d);
    drivetrain(d);
}

/// Every group of nodes not joined by beams to the main body (an engine whose mounts are a stock part, a
/// part whose brackets are missing) is held to the nearest body nodes by stiff mount beams.
fn mount_loose(d: &mut VehicleDef) {
    let n = d.nodes.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        let mut c = x;
        while p[c] != r {
            let nx = p[c];
            p[c] = r;
            c = nx;
        }
        r
    }
    for b in &d.beams {
        let (x, y) = (find(&mut parent, b.a), find(&mut parent, b.b));
        if x != y {
            parent[x] = y;
        }
    }
    let mut mass = vec![0.0; n];
    for i in 0..n {
        let r = find(&mut parent, i);
        mass[r] += d.nodes[i].mass;
    }
    let main = (0..n).max_by(|&a, &b| mass[a].partial_cmp(&mass[b]).unwrap()).unwrap_or(0);
    let main = find(&mut parent, main);
    let body: Vec<usize> = (0..n).filter(|&i| find(&mut parent, i) == main).collect();
    let mut pieces: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for i in 0..n {
        let r = find(&mut parent, i);
        if r != main {
            pieces.entry(r).or_default().push(i);
        }
    }
    let mut mounted = 0;
    let mut kg = 0.0;
    for (_, nodes) in pieces {
        let m: f64 = nodes.iter().map(|&i| d.nodes[i].mass).sum();
        // each node of the piece to the three nearest body nodes; heavier pieces get stiffer mounts
        let k = (m * 4000.0).clamp(2.0e4, 2.0e6);
        for &i in nodes.iter().take(24) {
            let p = d.nodes[i].pos;
            let mut near: Vec<(f64, usize)> = body.iter().map(|&j| ((d.nodes[j].pos - p).length_squared(), j)).collect();
            near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            for &(_, j) in near.iter().take(3) {
                let mut b = d.beams.first().cloned().unwrap_or_else(|| blank(i, j));
                b = BeamDef { a: i, b: j, kind: BeamKind::Normal, spring: k, damp: (k * 0.002).max(50.0), deform: f64::MAX, strength: f64::MAX, name: "mount".into(), break_group: String::new(), break_group_passive: false, deform_group: String::new(), ..b };
                b.precompression = 1.0;
                b.precompression_range = 0.0;
                d.beams.push(b);
            }
        }
        mounted += 1;
        kg += m;
    }
    if mounted > 0 {
        d.substitutes.push(format!("mounts: {mounted} loose piece(s) ({kg:.0} kg, e.g. an engine whose mounts are a stock part) were bolted to the body"));
    }
}

fn blank(a: usize, b: usize) -> BeamDef {
    BeamDef {
        a,
        b,
        kind: BeamKind::Normal,
        spring: 1.0e6,
        damp: 100.0,
        deform: f64::MAX,
        strength: f64::MAX,
        precompression: 1.0,
        precompression_range: 0.0,
        short_bound: 1.0,
        long_bound: 1.0,
        short_range: None,
        long_range: None,
        limit_spring: 0.0,
        limit_damp: 0.0,
        limit_damp_rebound: 0.0,
        damp_rebound: 100.0,
        damp_fast: f64::NAN,
        damp_rebound_fast: f64::NAN,
        damp_split: f64::INFINITY,
        spring_expansion: 1.0e6,
        damp_expansion: 100.0,
        deform_limit: f64::INFINITY,
        deform_limit_expansion: f64::INFINITY,
        break_group: String::new(),
        break_group_passive: false,
        deform_group: String::new(),
        name: String::new(),
    }
}

/// Devices whose input does not exist get one: a gearbox after the engine, a transfer case after the gearbox,
/// a plain shaft otherwise.
fn drivetrain(d: &mut VehicleDef) {
    let engine = d.devices.iter().find(|x| x.kind == "combustionEngine" || x.kind == "electricMotor").map(|x| x.name.clone());
    let Some(engine) = engine else { return };
    let has_gearbox = d.devices.iter().any(|x| x.kind.ends_with("Gearbox") || x.kind == "gearbox");
    for _ in 0..4 {
        let names: Vec<String> = d.devices.iter().map(|x| x.name.clone()).collect();
        let holes: Vec<String> = d
            .devices
            .iter()
            .filter(|x| !x.input.is_empty() && x.input != "dummy" && !names.contains(&x.input))
            .map(|x| x.input.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if holes.is_empty() {
            break;
        }
        for h in holes {
            let low = h.to_lowercase();
            let gearbox_name = d.devices.iter().find(|x| x.kind.ends_with("Gearbox")).map(|x| x.name.clone());
            let (kind, input, data, note) = if low.contains("gearbox") || low.contains("transmission") {
                (
                    "manualGearbox",
                    engine.clone(),
                    json!({"gearRatios": [-3.3, 0.0, 3.6, 2.2, 1.55, 1.2, 1.0, 0.82], "friction": 1.0, "stand_in": true}),
                    format!("{h}: a 6-speed gearbox (the stock one is not in the mod)"),
                )
            } else if low.contains("transfer") {
                let src = gearbox_name.clone().unwrap_or_else(|| "gearbox".into());
                ("splitShaft", src, json!({"torqueSplit": 0.6, "splitType": "viscous", "viscousCoef": 40.0, "stand_in": true}), format!("{h}: a transfer case sending 60 % of the torque to the rear"))
            } else if low.contains("clutch") || low.contains("converter") {
                ("shaft", engine.clone(), json!({"stand_in": true}), format!("{h}: a direct shaft"))
            } else {
                let src = gearbox_name.clone().unwrap_or_else(|| "gearbox".into());
                ("shaft", src, json!({"stand_in": true}), format!("{h}: a shaft from the gearbox"))
            };
            d.devices.push(DeviceDef { kind: kind.into(), name: h.clone(), input, input_index: 1, data });
            d.substitutes.push(format!("drivetrain: {note}"));
        }
    }
    let _ = has_gearbox;
}
