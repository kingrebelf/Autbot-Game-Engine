//! Agent tools and the `traffic` console command.

use super::world::{self, with_manager};
use super::*;
use crate::engine::Engine;

fn p2(v: &Value) -> Option<Vec2> {
    let a = v.as_array()?;
    Some(Vec2::new(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))
}

fn r2(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

/// Apply the settings fields of a tool call to a config.
fn apply_settings(cfg: &mut TrafficConfig, p: &Value) -> Result<(), String> {
    let f = |k: &str| p.get(k).and_then(Value::as_f64).map(|x| x as f32);
    if let Some(x) = f("density") {
        cfg.density = x.clamp(0.0, 20.0);
    }
    if let Some(x) = p.get("max_cars").and_then(Value::as_u64) {
        cfg.max_cars = (x as usize).min(5000);
    }
    if let Some(m) = p.get("personalities") {
        let mut mix: PersonalityMix = serde_json::from_value(m.clone()).map_err(|e| format!("personalities: {{calm, normal, aggressive, elderly, learner}} weights ({e})"))?;
        if let Some(o) = m.as_object() {
            for k in o.keys() {
                if Personality::parse(k).is_none() {
                    return Err(format!("personalities: unknown '{k}' (calm, normal, aggressive, elderly, learner)"));
                }
            }
            // weights not given are 0
            let g = |k: &str| o.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            mix = PersonalityMix { calm: g("calm"), normal: g("normal"), aggressive: g("aggressive"), elderly: g("elderly"), learner: g("learner") };
        }
        cfg.mix = mix;
    }
    if let Some(x) = p.get("seed").and_then(Value::as_u64) {
        cfg.seed = x;
    }
    if let Some(x) = f("parked_share") {
        cfg.parked_share = x.clamp(0.0, 1.0);
    }
    if let Some(x) = f("parking_trips") {
        cfg.parking_trips = x.clamp(0.0, 1.0);
    }
    match p.get("hour") {
        Some(Value::Null) => cfg.hour = None,
        Some(v) => cfg.hour = v.as_f64().map(|h| (h as f32).rem_euclid(24.0)),
        None => {}
    }
    if let Some(x) = f("materialize_radius") {
        cfg.materialize_radius = x.clamp(0.0, 2000.0);
    }
    if let Some(x) = p.get("max_materialized").and_then(Value::as_u64) {
        cfg.max_materialized = (x as usize).min(200);
    }
    if let Some(x) = f("coarse_radius") {
        cfg.coarse_radius = x.clamp(0.0, 100000.0);
    }
    if let Some(x) = p.get("respawn").and_then(Value::as_bool) {
        cfg.respawn = x;
    }
    if let Some(x) = p.get("buses").and_then(|v| v.as_bool()) {
        cfg.buses = x;
    }
    if let Some(x) = f("window") {
        cfg.window = if x <= 0.0 { 0.0 } else { x.clamp(300.0, 10000.0) };
    }
    if let Some(x) = p.get("any_year").and_then(Value::as_bool) {
        cfg.any_year = x;
    }
    if let Some(x) = f("far_draw_radius") {
        cfg.far_draw_radius = x.clamp(0.0, 5000.0);
    }
    Ok(())
}

fn area_of(e: &Engine, p: &Value) -> Result<Option<([f32; 2], f32)>, String> {
    if let Some(name) = p.get("settlement").and_then(Value::as_str) {
        let tag = format!("architect:{name}");
        let pts = crate::roadnet::tools::with_network(e, |net| net.roads_iter().filter(|r| r.source.starts_with(&tag)).flat_map(|r| r.centre.iter().map(|q| geom::xz(*q))).collect::<Vec<_>>()).unwrap_or_default();
        if pts.is_empty() {
            return Err(format!("no roads from settlement '{name}' in the road network (road_network_build {{settlement: \"{name}\"}} first)"));
        }
        let c = pts.iter().fold(Vec2::ZERO, |a, b| a + *b) / pts.len() as f32;
        let r = pts.iter().map(|q| q.distance(c)).fold(0.0, f32::max) + 20.0;
        return Ok(Some((c.into(), r)));
    }
    let r = p.get("radius").and_then(Value::as_f64).map(|x| x as f32);
    match (p.get("center").and_then(p2), r) {
        (Some(c), r) => Ok(Some((c.into(), r.unwrap_or(500.0)))),
        (None, Some(r)) => {
            let me = e.player_local();
            Ok(Some(([me.x as f32, me.z as f32], r)))
        }
        (None, None) => Ok(None),
    }
}

fn t_start(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut cfg = TrafficConfig { area: area_of(e, p)?, ..Default::default() };
    apply_settings(&mut cfg, p)?;
    let st = world::start(e, cfg)?;
    (e.city_life.no_traffic, e.city_life.traffic) = (false, false);
    Ok(json!({"started": true, "cars": st.cars, "target_on_road": r2(st.target), "spawned": st.spawned, "state": state(e, 8, 0)}))
}

fn t_stop(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let n = world::stop(e);
    e.city_life.no_traffic = true;
    Ok(json!({"stopped": n > 0, "cars_removed": n}))
}

fn state(e: &Engine, roads: usize, viol: usize) -> Value {
    let net_cong = |sim: &TrafficSim| crate::roadnet::tools::with_network(e, |net| sim.congestion(net)).unwrap_or_default();
    with_manager(e, |m| {
        let sim = &m.sim;
        let s = &sim.stats;
        let mut lv = [0usize; 4];
        for c in &sim.cars {
            lv[match c.level {
                "full" => 0,
                "rigid" => 1,
                "light" => 2,
                _ => 3,
            }] += 1;
        }
        let mut by_kind: HashMap<String, usize> = HashMap::new();
        for v in &sim.violations {
            *by_kind.entry(format!("{:?}", v.kind).to_lowercase()).or_default() += 1;
        }
        let cong: Vec<Value> = net_cong(sim)
            .into_iter()
            .take(roads)
            .map(|(r, n, v, lim, k)| json!({"road": r, "cars": n, "mean_speed_kmh": r2(v * 3.6), "limit_kmh": r2(lim * 3.6), "speed_ratio": r2(v / lim.max(0.1)), "cars_per_lane_km": r2(k)}))
            .collect();
        json!({
            "running": true,
            "settings": sim.cfg,
            "hour": r2(sim.hour),
            "counts": {"total": s.cars, "driving": s.driving, "parked": s.parked, "crashed_or_on_scene": s.crashed, "pulled_over": s.pulled_over, "target_on_road": r2(s.target)},
            "levels": {"full": lv[0], "rigid": lv[1], "light": lv[2], "abstract": lv[3], "abstract_coarse": s.coarse},
            "bus_stops": sim.stops.iter().map(|s| [r2(s.pos.x), r2(s.pos.y)]).collect::<Vec<_>>(),
            "buses": sim.cars.iter().filter(|c| c.bus.is_some()).map(|c| json!({"id": c.id, "stop": c.bus, "state": super::state_name(&c.state), "stood_s": super::bus::stood_s(sim, c).map(|s| r2(s as f32)), "position": c.pos.map(|p| [r2(p.x), r2(p.y)]), "vehicle": c.fleet})).collect::<Vec<_>>(),
            "mean_speed_kmh": r2(s.mean_speed_ms * 3.6),
            "trips_done": s.trips_done, "junction_entries": s.junction_entries, "lane_changes": s.lane_changes, "overtakes": s.overtakes, "parked_ok": s.parked_ok,
            "spawned": s.spawned, "despawned": s.despawned,
            "deadlocked": s.deadlocked, "max_stuck_s": r2(s.max_stuck_s), "recovered": s.recovered, "bodies_recovered": s.bodies_recovered,
            "far_cars_drawn": s.far_drawn,
            "violations": {"total": s.violations, "by_kind_recent": by_kind, "recent": sim.violations.iter().rev().take(viol).map(violation_json).collect::<Vec<_>>()},
            "congestion": cong,
            "ms": {"frame": r2(m.frame_ms), "sim_step": r2(s.ms_step), "glue": r2(m.glue_ms), "far_cars": r2(m.far_ms), "decisions_fine": r2(s.ms_fine), "decisions_coarse": r2(s.ms_coarse), "us_per_fine_car": r2(s.us_per_fine_car), "us_per_coarse_car": r2(s.us_per_coarse_car)},
        })
    })
    .unwrap_or_else(|| json!({"running": false}))
}

fn t_state(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let roads = p.get("roads").and_then(Value::as_u64).unwrap_or(10) as usize;
    let viol = p.get("violations").and_then(Value::as_u64).unwrap_or(20) as usize;
    let mut v = state(e, roads, viol);
    if p.get("touching").and_then(Value::as_bool).unwrap_or(false) {
        let list = with_manager(e, |m| {
            let who = |id: CarId| m.sim.car(id).map(|c| json!({"id": id, "body": c.body.name(), "state": state_name(&c.state), "speed_ms": r2(c.v), "why": c.why, "level": c.level}));
            m.sim.touching().iter().map(|t| json!({"kind": t.kind, "depth_m": r2(t.depth), "at": [r2(t.at.x), r2(t.at.y)], "car": who(t.a), "other": if matches!(t.kind, "person" | "vehicle") { json!({"entity": t.b}) } else { json!(who(t.b)) }})).collect::<Vec<_>>()
        });
        v["touching"] = json!(list.unwrap_or_default());
    }
    Ok(v)
}

fn t_set(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let r = with_manager(e, |m| apply_settings(&mut m.sim.cfg, p)).ok_or("traffic is not running here (traffic_start first)")?;
    r?;
    Ok(state(e, 5, 5))
}

fn t_emergency(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let me = e.player_local();
    let to = p.get("to").and_then(p2).unwrap_or(Vec2::new(me.x as f32, me.z as f32));
    let from = p.get("from").and_then(p2);
    let b = world::body(e);
    let _ = b;
    let r = with_manager(e, |m| {
        crate::roadnet::tools::with_network(e, |net| {
            let from = from.unwrap_or_else(|| {
                // a lane about 300 m from the destination
                let mut best = (f32::MAX, to);
                for l in net.lanes_iter() {
                    let q = geom::xz(geom::at(&l.points, l.length * 0.5).0);
                    let d = (q.distance(to) - 300.0).abs();
                    if d < best.0 {
                        best = (d, q);
                    }
                }
                best.1
            });
            spawn::dispatch_emergency(&mut m.sim, net, from, to).map(|id| (id, from))
        })
    });
    let (id, from) = r.ok_or("traffic is not running here (traffic_start first)")?.ok_or("no road network here")??;
    Ok(json!({"id": id, "from": [from.x.round(), from.y.round()], "to": [to.x.round(), to.y.round()], "note": "follow it with traffic_car {id}; cars ahead pull over, it passes red lights with care"}))
}

fn t_car(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let me = e.player_local();
    let me = Vec2::new(me.x as f32, me.z as f32);
    let id = p.get("id").and_then(Value::as_u64).map(|x| x as u32);
    let r = with_manager(e, |m| {
        let id = id.or_else(|| m.sim.cars.iter().filter(|c| c.on_road()).filter_map(|c| c.pos.map(|q| (q.distance(me), c.id))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1));
        let Some(id) = id else { return Err("no traffic cars".to_string()) };
        crate::roadnet::tools::with_network(e, |net| m.sim.describe_car(net, id)).flatten().ok_or_else(|| format!("no traffic car {id}"))
    });
    r.ok_or("traffic is not running here (traffic_start first)")?
}

fn t_incident(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let secs = p.get("seconds").and_then(Value::as_f64).unwrap_or(180.0);
    let at = p.get("at").and_then(p2);
    let id = p.get("id").and_then(Value::as_u64).map(|x| x as u32);
    let r = with_manager(e, |m| {
        let id = id.or_else(|| {
            let q = at?;
            m.sim.cars.iter().filter(|c| matches!(c.state, CarState::Driving)).filter_map(|c| c.pos.map(|x| (x.distance(q), c.id))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
        });
        let Some(id) = id else { return Err("pass id or at: [x, z]".to_string()) };
        if m.sim.crash(id, secs, Some("incident (traffic_incident)".into())) { Ok(id) } else { Err(format!("car {id} is not driving")) }
    });
    let id = r.ok_or("traffic is not running here (traffic_start first)")??;
    Ok(json!({"crashed": id, "seconds": secs}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
    let settings = |t: Tool| {
        t.param(num("density", "Multiplies the road network's traffic density profiles (vehicles per hour per lane by road class and hour; default 1).").range(0.0, 20.0))
            .param(int("max_cars", "Most cars on the road at once (default 2000); parked cars are extra, up to the same number."))
            .param(obj("personalities", "Weights of driver personalities: {calm, normal, aggressive, elderly, learner} (default 0.2, 0.5, 0.15, 0.1, 0.05). Missing names get 0."))
            .param(num("parked_share", "Share of the parking spaces in the area with a car in them at the start (default 0.3; in a city too big to fill, where hardly a kerb is free, 2.7 times as many).").range(0.0, 1.0))
            .param(num("parking_trips", "Share of trips that end in a parking space (default 0.3); the others end at a random place and start a new trip.").range(0.0, 1.0))
            .param(any("hour", "Hour of the day for the density profiles, 0-24 (default: follow the clock; null to follow it again)."))
            .param(num("materialize_radius", "Cars within this distance of the camera get a body (default 220 m); the rest are abstract.").range(0.0, 2000.0))
            .param(int("max_materialized", "Most cars with a body at once (default 40)."))
            .param(num("coarse_radius", "Abstract cars further than this from the camera update every half second (default 300 m).").range(0.0, 100000.0))
            .param(boolean("respawn", "Keep the density by spawning cars and giving finished cars new trips (default true)."))
            .param(num("far_draw_radius", "Cars without a body are drawn as simple instanced cars out to this distance from the camera, so views from above look as busy as the traffic is (default 1500 m, 0 = off).").range(0.0, 5000.0))
            .param(num("window", "In a city too big to fill (more than 120 km of lanes) the cars are kept within this distance of the camera, as dense as the streets there ask for, and go with it (default 1200 m, 0 = spread max_cars over the whole network).").range(0.0, 10000.0))
            .param(boolean("any_year", "Drive also on the streets of places from before there were cars (1912). Default false: those get no cars, and streets up to 1960 get fewer than today."))
            .param(boolean("buses", "Buses go round the bus stops of the towns here between 5:00 and 23:30, wait at each and take on the commuters who stand there (default true)."))
    };
    vec![
        settings(Tool::new("traffic_start", "traffic", "Start traffic on this body's road network: procedural cars (sedans, estates, hatchbacks, SUVs, pickups, vans in varied paint) fill the roads in an area at the density the network's profiles give for the hour, times `density`, plus parked cars. Each driver has a personality and follows the car ahead (IDM), changes lane and overtakes (MOBIL), obeys signals, stop and give-way signs and roundabouts, keeps junctions clear, stops for people, parks, pulls over for emergency vehicles. Cars near the camera are real vehicles; distant ones are abstract and cheap. Replaces running traffic. See docs/TRAFFIC.md.")
            .param(arr("center", "Centre of the area [x, z] (default: the whole network, or round the player when only radius is given)."))
            .param(num("radius", "Radius of the area, m (default 500 with center).").range(10.0, 100000.0))
            .param(string("settlement", "Use the area of this architect settlement's roads (its plan name)."))
            .param(int("seed", "Random seed (default 1): the same seed and settings on the same loaded road network give the same traffic.")))
            .returns("{started, cars, target_on_road, spawned, state}")
            .run(t_start),
        Tool::new("traffic_stop", "traffic", "Stop the traffic on this body: every traffic car is removed and its parking spaces are freed.").returns("{stopped, cars_removed}").run(t_stop),
        Tool::new("traffic_state", "traffic", "How traffic is doing: cars per simulation level (full, rigid, light, abstract), driving, parked, crashed, pulled over, mean speed, trips done, junction entries, lane changes, overtakes, the most congested roads, violations (red lights, speeding, wrong way, collisions) and CPU ms per frame.")
            .param(int("roads", "How many of the most congested roads to list (default 10)."))
            .param(int("violations", "How many recent violations to list (default 20)."))
            .param(boolean("touching", "Also list every traffic car whose outline reaches into another car, a person or a vehicle now (default false)."))
            .returns("{running, settings, hour, counts, levels, mean_speed_kmh, trips_done, junction_entries, lane_changes, overtakes, parked_ok, spawned, despawned, deadlocked, max_stuck_s, recovered, violations: {total, by_kind_recent, recent}, congestion: [{road, cars, mean_speed_kmh, limit_kmh, speed_ratio, cars_per_lane_km}], ms, touching?: [{kind: \"same lane\" | \"neighbouring lanes\" | \"junction\" | \"bay\" | \"person\" | \"vehicle\", depth_m, at, car, other}]}")
            .run(t_state),
        settings(Tool::new("set_traffic", "traffic", "Change the running traffic's settings: density, car limits, personality mix, parking, hour, level radii. Cars come and go over the next seconds to meet a new density."))
            .returns("same as traffic_state")
            .run(t_set),
        Tool::new("dispatch_emergency", "traffic", "Send an emergency vehicle (a white van with flashing hazards) along the emergency route to a place. The cars ahead pull over to the kerb and stop until it has passed; it passes red lights slowly once cross traffic has stopped. It stays a minute at the destination.")
            .param(arr("to", "Destination [x, z] (default: the player)."))
            .param(arr("from", "Where it starts [x, z] (default: a road about 300 m from the destination)."))
            .returns("{id, from, to}")
            .run(t_emergency),
        Tool::new("traffic_car", "traffic", "One traffic car's driver state: personality and its parameters, simulation level, where it is (lane or connector, distance, lateral offset), speed and desired speed, the car ahead and the gap, what it is doing and why (decision), its next turn and the light, the roads still to take, destination, lights, violations.")
            .param(int("id", "Traffic car id (default: the one nearest the player)."))
            .returns("{id, body, personality, emergency, state, level, fleet_vehicle, position, on, s, lateral, speed_ms, desired_ms, accel, leader, gap_m, decision, next_turn, granted, route_roads, destination, indicator, brake_lights, hazards, pulling_over_for, overtaking, params, waiting_s, violations}")
            .run(t_car),
        Tool::new("traffic_incident", "traffic", "Make a traffic car break down or crash where it is: it stops with its hazards on for a while and the traffic behind queues, changes lane or overtakes round it.")
            .param(int("id", "Traffic car id."))
            .param(arr("at", "Or: the driving car nearest this point [x, z]."))
            .param(num("seconds", "How long it stays (default 180).").range(1.0, 36000.0))
            .returns("{crashed, seconds}")
            .run(t_incident),
    ]
}

/// Console: `traffic` (state), `traffic start [max_cars] [density]`, `traffic stop`, `traffic density <x>`,
/// `traffic emergency` (to the player), `traffic car [id]`.
pub fn console(e: &mut Engine, args: &[&str]) -> Result<String, String> {
    match args.first().copied() {
        None | Some("state") => {
            let s = state(e, 3, 0);
            if s["running"] != json!(true) {
                return Ok("traffic is not running (traffic start [max_cars] [density])".into());
            }
            Ok(format!(
                "{} cars ({} driving, {} parked); levels full {} rigid {} light {} abstract {}; mean {} km/h; trips {}; violations {}; deadlocked {}; {} ms/frame",
                s["counts"]["total"], s["counts"]["driving"], s["counts"]["parked"], s["levels"]["full"], s["levels"]["rigid"], s["levels"]["light"], s["levels"]["abstract"], s["mean_speed_kmh"], s["trips_done"], s["violations"]["total"], s["deadlocked"], s["ms"]["frame"]
            ))
        }
        Some("start") => {
            let mut p = json!({});
            if let Some(n) = args.get(1).and_then(|x| x.parse::<u64>().ok()) {
                p["max_cars"] = json!(n);
            }
            if let Some(d) = args.get(2).and_then(|x| x.parse::<f64>().ok()) {
                p["density"] = json!(d);
            }
            let r = t_start(e, &p)?;
            Ok(format!("traffic started: {} cars", r["cars"]))
        }
        Some("stop") => Ok(format!("traffic stopped: {} cars removed", t_stop(e, &json!({}))?["cars_removed"])),
        Some("density") => {
            let d = args.get(1).and_then(|x| x.parse::<f64>().ok()).ok_or("traffic density <multiplier>")?;
            t_set(e, &json!({"density": d}))?;
            Ok(format!("traffic density x{d}"))
        }
        Some("emergency") => {
            let r = t_emergency(e, &json!({}))?;
            Ok(format!("emergency vehicle {} on its way from {}", r["id"], r["from"]))
        }
        Some("car") => {
            let mut p = json!({});
            if let Some(id) = args.get(1).and_then(|x| x.parse::<u64>().ok()) {
                p["id"] = json!(id);
            }
            let r = t_car(e, &p)?;
            Ok(format!("car {} ({}, {}): {} at {} m/s, {}", r["id"], r["personality"], r["level"], r["state"], r["speed_ms"], r["decision"]))
        }
        Some(x) => Err(format!("traffic: unknown '{x}' (start [max_cars] [density], stop, state, density <x>, emergency, car [id]; trafficloop <n> is the simple loop demo)")),
    }
}
