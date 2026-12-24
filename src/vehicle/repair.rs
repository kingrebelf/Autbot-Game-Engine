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
    BeamDef { a, b, ..Default::default() }
}

/// The kind of gearbox and its number of gears a missing part's name speaks of ("etk_transmission_6M",
/// "..._8A", "..._7DCT", "..._CVT", "..._6S_seq").
fn gearbox_of(missing: &[String]) -> (&'static str, usize) {
    for m in missing {
        let part = m.split_once(": ").map(|x| x.1).unwrap_or(m).to_lowercase();
        if !(part.contains("transmission") || part.contains("gearbox")) {
            continue;
        }
        let words: Vec<&str> = part.split('_').collect();
        let gears = words.iter().find_map(|w| w.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<usize>().ok()).filter(|n| (2..=12).contains(n));
        let is = |k: &[&str]| words.iter().any(|w| k.contains(&w.trim_start_matches(|c: char| c.is_ascii_digit())));
        let kind = if is(&["cvt"]) {
            "cvtGearbox"
        } else if is(&["dct", "dsg", "dualclutch"]) {
            "dctGearbox"
        } else if is(&["seq", "sequential", "sq", "race"]) {
            "sequentialGearbox"
        } else if is(&["a", "at", "auto", "automatic"]) {
            "automaticGearbox"
        } else {
            "manualGearbox"
        };
        return (kind, gears.unwrap_or(6));
    }
    ("manualGearbox", 6)
}

/// Gear ratios for `n` gears that suit a final drive: about 12.6 to 1 overall in first, a long top gear, the
/// steps closing up as the gears rise.
fn gear_set(n: usize, fd: f64) -> Vec<f64> {
    let first = (12.6 / fd).clamp(2.4, 4.8);
    let top = (2.75 / fd).clamp(0.55, 1.05);
    let mut out = vec![-(first * 0.92 * 100.0).round() / 100.0, 0.0];
    for i in 0..n {
        let t = if n > 1 { i as f64 / (n - 1) as f64 } else { 0.0 };
        // (more of the way in the first shifts)
        let u = 1.0 - (1.0 - t).powf(1.35);
        out.push((first * (top / first).powf(u) * 100.0).round() / 100.0);
    }
    out
}

/// Devices whose input does not exist get one: a gearbox after the engine, a transfer case after the gearbox,
/// a plain shaft otherwise. What the missing part was called says what kind.
fn drivetrain(d: &mut VehicleDef) {
    let engine = d.devices.iter().find(|x| x.kind == "combustionEngine" || x.kind == "electricMotor").map(|x| x.name.clone());
    let Some(engine) = engine else { return };
    // the ratio after the gearbox, along the way to a driven wheel
    let fd = {
        let ratio = |x: &DeviceDef| super::engine::val(&x.data, "gearRatio", 1.0).abs().max(0.01);
        let mut best = 1.0f64;
        for x in d.devices.iter().filter(|x| x.data.get("connectedWheel").is_some()) {
            let (mut r, mut cur) = (ratio(x), x);
            for _ in 0..20 {
                let Some(p) = d.devices.iter().find(|y| y.name == cur.input).filter(|p| !p.kind.ends_with("Gearbox") && p.kind != "combustionEngine") else { break };
                r *= ratio(p);
                cur = p;
            }
            best = best.max(r);
        }
        if best > 1.5 { best } else { 3.7 }
    };
    let says = |d: &VehicleDef, k: &str| d.missing.iter().any(|m| m.to_lowercase().split_once(": ").is_some_and(|(_, p)| (p.contains("transfer") || p.contains("driveshaft")) && p.contains(k)));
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
            let clutch = d.devices.iter().find(|x| matches!(x.kind.as_str(), "frictionClutch" | "torqueConverter")).map(|x| x.name.clone());
            let (kind, input, data, note) = if low.contains("gearbox") || low.contains("transmission") {
                let (kind, n) = gearbox_of(&d.missing);
                let set = gear_set(n, fd);
                let what = match kind { "automaticGearbox" => "automatic", "dctGearbox" => "dual clutch", "sequentialGearbox" => "sequential", "cvtGearbox" => "CVT", _ => "manual" };
                let note = format!("{h}: a {n}-speed {what} gearbox to suit the {fd:.2} final drive (the stock one is not in the mod)");
                let mut data = json!({"gearRatios": set, "friction": 1.0, "stand_in": true});
                if kind == "cvtGearbox" {
                    data["minGearRatio"] = json!(1.5 / fd);
                    data["maxGearRatio"] = json!(12.0 / fd);
                }
                (kind, clutch.unwrap_or(engine.clone()), data, note)
            } else if low.contains("transfer") {
                let src = gearbox_name.clone().unwrap_or_else(|| "gearbox".into());
                let outputs: std::collections::BTreeSet<i64> = d.devices.iter().filter(|x| x.input == h).map(|x| x.input_index).collect();
                if outputs.len() < 2 || (says(d, "rwd") && !says(d, "awd")) {
                    ("shaft", src, json!({"stand_in": true}), format!("{h}: a plain output shaft (one driven axle)"))
                } else {
                    ("splitShaft", src, json!({"splitType": "viscous", "viscousCoef": 40.0, "viscousTorque": 2500.0, "stand_in": true}), format!("{h}: a transfer case that drives the rear and brings the front in as the rear slips"))
                }
            } else if low.contains("converter") {
                ("torqueConverter", engine.clone(), json!({"stand_in": true}), format!("{h}: a torque converter"))
            } else if low.contains("clutch") {
                ("frictionClutch", engine.clone(), json!({"stand_in": true}), format!("{h}: a clutch that holds the engine's torque"))
            } else {
                let src = gearbox_name.clone().unwrap_or_else(|| "gearbox".into());
                ("shaft", src, json!({"stand_in": true}), format!("{h}: a shaft from the gearbox"))
            };
            d.devices.push(DeviceDef { kind: kind.into(), name: h.clone(), input, input_index: 1, data });
            d.substitutes.push(format!("drivetrain: {note}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_gearbox_is_told_by_its_name() {
        let k = |p: &str| gearbox_of(&[format!("etk_transmission|x: {p}")]);
        assert_eq!(k("etk_transmission_6M"), ("manualGearbox", 6));
        assert_eq!(k("etk_transmission_8A_sport"), ("automaticGearbox", 8));
        assert_eq!(k("etk_transmission_7DCT"), ("dctGearbox", 7));
        assert_eq!(k("x_transmission_CVT").0, "cvtGearbox");
        assert_eq!(k("x_transmission_6SQ_race"), ("sequentialGearbox", 6));
        for fd in [3.07, 3.9, 4.6] {
            let g = gear_set(6, fd);
            println!("final drive {fd}: {g:?}");
            assert!(g[2] > g[3] && g[6] > g[7] && g[2] / g[3] > g[6] / g[7], "steps close up");
        }
    }
}
