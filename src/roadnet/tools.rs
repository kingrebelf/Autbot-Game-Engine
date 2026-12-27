//! The road network in the engine: one network per body, agent tools, drawing (markings and signal heads whose
//! lamps follow the controllers), feeding navigation, saving with scenes.

use super::class::{self, RoadInput};
use super::draw::{mark_mesh, MarkSpec};
use super::edit::End;
use super::geom::{self, xz};
use super::*;
use crate::engine::Engine;
use crate::scene::Entity;
use serde_json::{json, Value};
use std::sync::Mutex;

struct Lamp {
    entity: u32,
    junction: JunctionId,
    conns: Vec<u16>,
    /// 0 red, 1 yellow, 2 green
    color: u8,
}

#[derive(Default)]
struct State {
    nets: BTreeMap<String, RoadNetwork>,
    lamps: Vec<Lamp>,
    lamps_scanned: bool,
    last_step: f64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

fn body(e: &Engine) -> String {
    e.cosmos.bodies[e.frame_body].def.name.clone()
}

fn net_of(e: &Engine) -> Result<RoadNetwork, String> {
    let b = body(e);
    with(|s| s.nets.get(&b).cloned()).ok_or_else(|| "no road network here yet: call road_network_build first".to_string())
}

fn put_net(e: &Engine, mut n: RoadNetwork) {
    n.touched();
    let b = body(e);
    with(|s| {
        s.nets.insert(b, n);
    });
}

/// The entry point for engine systems (the traffic AI): run `f` on the network of the body the engine is on, under
/// its lock. None when no network has been built there. Keep `f` short: the per-frame signal step waits on the lock.
pub fn with_network<R>(e: &Engine, f: impl FnOnce(&mut RoadNetwork) -> R) -> Option<R> {
    let b = body(e);
    with(|s| s.nets.get_mut(&b).map(f))
}

/// For another thread: what copies the network of the body the engine is on, a few roads at a time, so that whoever
/// needs the network meanwhile hardly waits. None when there is none (any more).
pub fn copy_in_steps(e: &Engine) -> impl FnOnce() -> Option<RoadNetwork> + Send + 'static {
    let b = body(e);
    move || {
        'again: loop {
            let mut to = RoadNetwork::default();
            let (mut from, mut revision) = (0, None);
            loop {
                const N: usize = 4;
                let done = with(|s| {
                    let t = std::time::Instant::now();
                    let n = s.nets.get(&b)?;
                    // (changed meanwhile: from the start)
                    if *revision.get_or_insert(n.revision) != n.revision {
                        return Some(None);
                    }
                    loop {
                        if n.copy_part(&mut to, from, N) {
                            return Some(Some(true));
                        }
                        from += N;
                        if t.elapsed().as_micros() > 100 {
                            return Some(Some(false));
                        }
                    }
                })?;
                match done {
                    None => continue 'again,
                    Some(true) => return Some(to),
                    Some(false) => {}
                }
                // (a lock is not handed on: whoever takes it again at once keeps the frame waiting until all is copied)
                std::thread::sleep(std::time::Duration::from_micros(300));
            }
        }
    }
}

/// Edit the network in place under the lock.
fn edit<R>(e: &Engine, f: impl FnOnce(&mut RoadNetwork) -> Result<R, String>) -> Result<R, String> {
    let b = body(e);
    with(|s| {
        let n = s.nets.get_mut(&b).ok_or_else(|| "no road network here yet: call road_network_build first".to_string())?;
        f(n)
    })
}

fn fnum(p: &Value, k: &str) -> Option<f32> {
    p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32)
}

fn p2(v: &Value) -> Option<Vec2> {
    let a = v.as_array()?;
    Some(Vec2::new(a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))
}

fn now(e: &Engine) -> f64 {
    e.time
}

/// Rules from an architect era: signals, signs, parking and paint belong to modern places.
pub fn config_for_era(era: &str) -> Config {
    let modern = matches!(era, "modern" | "near_future" | "far_future" | "");
    Config { signals: modern, parking: modern, markings: modern || era == "industrial", midblock_spacing_m: if modern { 180.0 } else { 0.0 }, ..Default::default() }
}

/// A lot to lay out: centre, size, axis angle, rectangles to keep out of.
pub struct LotDef {
    pub centre: Vec3,
    pub size: Vec2,
    pub angle_deg: f32,
    pub keepout: Vec<parking::Keepout>,
    /// see `Lot::painted`
    pub painted: bool,
}

/// An architect settlement plan as builder input: its roads, its car parks (keeping out of the buildings they
/// surround) and the rules for its era.
pub fn from_settlement(plan: &crate::architect::settlement::SettlementPlan, name: &str) -> (Vec<RoadInput>, Vec<LotDef>, Config) {
    let mut roads: Vec<RoadInput> = plan.roads.iter().map(|r| class::from_architect(r, name)).collect();
    let lines: Vec<(Vec<Vec2>, f32)> = plan.roads.iter().map(|r| (r.points.iter().map(|p| Vec2::new(p[0], p[2])).collect(), r.width_m * 0.5)).collect();
    // streets that stop at the edge of a square (a market place) run on across it: they meet in its middle
    for sq in &plan.squares {
        // (round a green or a square with streets on its sides they go round)
        if sq.kind == "yard" || sq.kind.starts_with("pocket") || plan.roads.iter().any(|r| r.role == "square") {
            continue;
        }
        let c = Vec2::from(sq.centre);
        let reach = Vec2::from(sq.size).length() * 0.5 + 15.0;
        // (only what stops there in the open: a street that has met another, or turns round, does not cross the square)
        let open = |k: usize, last: bool, p: Vec2| plan.roads[k].ease()[usize::from(last)] < 0.1 && !lines.iter().enumerate().any(|(j, (l, half))| j != k && plan.roads[j].class != "path" && l.len() > 1 && crate::architect::geom::dist_point_poly(p, l).0 < *half);
        let ends: Vec<(usize, bool)> = lines
            .iter()
            .enumerate()
            .flat_map(|(k, (l, _))| {
                let first = l.first().map(|p| (k, false, *p));
                first.into_iter().chain(l.last().map(|p| (k, true, *p)))
            })
            .filter(|&(k, last, p)| p.distance(c) < reach && open(k, last, p))
            .map(|(k, last, _)| (k, last))
            .collect();
        if ends.len() < 2 {
            continue;
        }
        for (k, at_end) in ends {
            let r = &mut roads[k];
            let y = if at_end { r.points.last() } else { r.points.first() }.map_or(0.0, |p| p[1]);
            let cp = vec![c.x, y, c.y];
            if at_end {
                r.points.push(cp);
            } else {
                r.points.insert(0, cp);
            }
            // the added stretch has no structures; shift the ones measured from the start
            if !at_end {
                let add = Vec2::new(r.points[1][0], r.points[1][r.points[1].len() - 1]).distance(c);
                for b in r.bridges.iter_mut().chain(r.tunnels.iter_mut()) {
                    b[0] += add;
                    b[1] += add;
                }
            }
        }
    }
    let era = plan.buildings.first().map(|b| b.era.clone()).unwrap_or_else(|| plan.stats.get("era").and_then(|v| v.as_str()).unwrap_or("modern").to_string());
    let year = plan.year_or_era();
    roads.iter_mut().for_each(|r| r.year = Some(year));
    let mut lots = vec![];
    for f in plan.features.iter().filter(|f| f.kind == "parking") {
        let c = Vec2::new(f.pos[0], f.pos[2]);
        let size = Vec2::new(f.size[0], f.size[2]);
        let reach = size.length() * 0.5 + 30.0;
        let keepout = plan
            .buildings
            .iter()
            .filter(|b| b.obb.c.distance(c) < reach + b.obb.half.length())
            .map(|b| parking::Keepout { c: [b.obb.c.x, b.obb.c.y], angle_deg: b.obb.angle.to_degrees(), half: [b.obb.half.x + 1.0, b.obb.half.y + 1.0] })
            .collect();
        lots.push(LotDef { centre: Vec3::from(f.pos), size, angle_deg: f.yaw_deg, keepout, painted: plan.facility.is_none() && crate::architect::yards::paints_lot(&era, f) });
    }
    let region = plan.buildings.first().map(|b| b.region.as_str()).unwrap_or("");
    let cfg = Config { yellow_centre: crate::architect::kit::yellow_centre(region), left_hand: crate::architect::kit::drives_left(region), ..config_for_era(&era) };
    (roads, lots, cfg)
}

// ------------------------------------------------------------------ navigation

/// Replace the network's roads and walkways in the navigation world (walkers then use sidewalks and
/// crossings). Navigation roads that the network covers (the same road sent by its builder) are replaced.
fn sync_nav(e: &mut Engine, net: &RoadNetwork, replace_covered: bool) -> Value {
    let b = body(e);
    let roads = net.nav_roads();
    let walks = net.nav_footpaths();
    let lh = net.config.left_hand;
    let w = std::sync::Arc::make_mut(e.nav.worlds.entry(b).or_default());
    let before = w.roads.edges.len();
    // (the box round each road first: a city has thousands of them)
    let boxes: Vec<(Vec2, Vec2, f32, &Road)> = net
        .roads_iter()
        .map(|r| {
            let hw = r.profile.half_width(lh) + 1.5;
            let (lo, hi) = r.centre.iter().map(|p| geom::xz(*p)).fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(p), b.max(p)));
            (lo - hw, hi + hw, hw, r)
        })
        .collect();
    let covered = |a: [f32; 2], bb: [f32; 2]| {
        let (lo, hi) = (Vec2::from(a).min(Vec2::from(bb)), Vec2::from(a).max(Vec2::from(bb)));
        boxes.iter().filter(|b| lo.cmpge(b.0).all() && hi.cmple(b.1).all()).any(|&(_, _, hw, r)| {
            geom::project(&r.centre, Vec2::from(a)).0 < hw && geom::project(&r.centre, Vec2::from(bb)).0 < hw
        })
    };
    let nodes = w.roads.nodes.clone();
    w.roads.edges.retain(|ed| {
        if ed.name.starts_with("rn:") {
            return false;
        }
        !(replace_covered && ed.kind.vehicles && covered(nodes[ed.a], nodes[ed.b]))
    });
    let removed = before - w.roads.edges.len();
    w.roads.rebuild();
    let mut added = 0;
    let mut err = Value::Null;
    match w.roads.add(&roads) {
        Ok(n) => added += n,
        Err(x) => err = json!(x),
    }
    match w.roads.add(&walks) {
        Ok(n) => added += n,
        Err(x) => err = json!(x),
    }
    w.reindex();
    json!({"removed_segments": removed, "added_segments": added, "roads": roads.len(), "walkways": walks.len(), "error": err})
}

// ------------------------------------------------------------------ drawing

fn remove_tagged(e: &mut Engine, pred: impl Fn(&Entity) -> bool) -> usize {
    // (far road pieces are kept in the world store)
    crate::world::remove_where(e, "\"roadnet", pred)
}

/// Draw markings for these roads (all when None) and the signal heads; returns counts.
fn draw(e: &mut Engine, net: &RoadNetwork, roads: Option<&[RoadId]>, lots: bool, junctions: Option<&[JunctionId]>) -> Value {
    let b = body(e);
    let home = if e.frame_body == e.cosmos.home { String::new() } else { b.clone() };
    let road_ids: Vec<RoadId> = match roads {
        Some(r) => r.to_vec(),
        None => net.roads_iter().map(|r| r.id).collect(),
    };
    let tags: std::collections::HashSet<String> = road_ids.iter().map(|r| format!("roadnet:road:{}", r.0)).collect();
    let all = roads.is_none();
    remove_tagged(e, |x| x.tags.iter().any(|t| t == "roadnet") && (all || x.tags.iter().any(|t| tags.contains(t))));
    if lots {
        remove_tagged(e, |x| x.tags.iter().any(|t| t.starts_with("roadnet:lot:")));
    }
    let js: Option<std::collections::HashSet<JunctionId>> = junctions.map(|j| j.iter().copied().collect());
    remove_tagged(e, |x| x.tags.iter().any(|t| t.starts_with("roadnet:signal:")) && js.as_ref().map(|s| x.tags.iter().any(|t| t.strip_prefix("roadnet:signal:").and_then(|n| n.parse::<u32>().ok()).map(|n| s.contains(&JunctionId(n))).unwrap_or(false))).unwrap_or(true));
    if road_ids.iter().any(|&id| net.road(id).is_some_and(|r| r.source.starts_with("architect:"))) {
        crate::vehicle::world::refresh_decks(e);
    }
    let ground = |x: f32, z: f32| e.ground(x, z);
    // paint sits just above the drawn road: the higher of the lane and the ground round it, plus a little
    let lift = |v: Vec3| {
        let g = [ground(v.x, v.z), ground(v.x + 1.5, v.z), ground(v.x - 1.5, v.z), ground(v.x, v.z + 1.5), ground(v.x, v.z - 1.5)].into_iter().fold(f32::MIN, f32::max);
        Vec3::new(v.x, (v.y + 0.03).max(g + 0.09), v.z)
    };
    let mut meshes = vec![];
    let mut spawn: Vec<Entity> = vec![];
    let mut tris = 0;
    let mut marks = |m: draw::Markings, tag: String, graded: bool, meshes: &mut Vec<(String, crate::treegen::Mesh)>, spawn: &mut Vec<Entity>| {
        if m.is_empty() {
            return;
        }
        let mut m = m;
        // A lane stores centreline heights. Follow the same crowned deck
        // as the wheels for paint at the edges and across junctions.
        m.lift(&|p| {
            if graded && let Some(h) = e.vehicles.decks.height(p.x as f64, p.z as f64) {
                Vec3::new(p.x, h as f32 + 0.03, p.z)
            } else {
                lift(p)
            }
        });
        let origin = m.tris[0][0];
        let spec = MarkSpec::from(&m, origin);
        let name = format!("arch:m{:x}", hash(&serde_json::to_string(&spec).unwrap_or_default()));
        tris += m.tris.len();
        meshes.push((name.clone(), mark_mesh(&spec)));
        spawn.push(Entity { mesh: name, position: origin.to_array(), scale: [1.0; 3], color: [1.0; 3], tags: vec!["roadnet".into(), "roadnet:markings".into(), tag], data: json!({"kit": {"m": spec}}), body: home.clone(), ..Default::default() });
    };
    for &r in &road_ids {
        let lines = net.road(r).map(|x| !x.source.starts_with("architect:")).unwrap_or(true);
        marks(net.road_markings(r, lines), format!("roadnet:road:{}", r.0), !lines, &mut meshes, &mut spawn);
    }
    if lots {
        for l in net.lots.iter().flatten().filter(|l| !l.painted) {
            marks(net.lot_markings(l.id), format!("roadnet:lot:{}", l.id), false, &mut meshes, &mut spawn);
        }
    }
    let nm = spawn.len();
    // signal heads
    let mut heads = 0;
    let mut lamp_ents: Vec<(Entity, JunctionId, Vec<u16>, u8)> = vec![];
    for (j, _leg, pos, facing, conns) in net.signal_heads() {
        if js.as_ref().is_some_and(|s| !s.contains(&j)) {
            continue;
        }
        heads += 1;
        let gy = ground(pos.x, pos.z);
        let tag = format!("roadnet:signal:{}", j.0);
        let yaw = facing.x.atan2(-facing.y).to_degrees();
        let tags = vec!["roadnet".to_string(), "roadnet:signals".to_string(), tag.clone()];
        spawn.push(Entity { mesh: "cylinder".into(), position: [pos.x, gy + 1.7, pos.z], scale: [0.14, 3.4, 0.14], color: [0.08, 0.08, 0.09], tags: tags.clone(), collider: true, body: home.clone(), ..Default::default() });
        let head = Vec3::new(pos.x, gy + 3.55, pos.z);
        spawn.push(Entity { mesh: "cube".into(), position: head.to_array(), rotation: [yaw, 0.0, 0.0], scale: [0.38, 1.05, 0.28], color: [0.02, 0.02, 0.02], tags: tags.clone(), body: home.clone(), ..Default::default() });
        for (k, dy) in [(0u8, 0.33f32), (1, 0.0), (2, -0.33)] {
            let p = head + Vec3::new(facing.x * 0.16, dy, facing.y * 0.16);
            lamp_ents.push((Entity { mesh: "sphere".into(), position: p.to_array(), scale: [0.22; 3], color: lamp_color(k, false), tags: tags.clone(), data: json!({"roadnet_lamp": {"junction": j.0, "conns": conns, "color": k}}), body: home.clone(), ..Default::default() }, j, conns.clone(), k));
        }
    }
    e.add_generated_meshes(&meshes);
    for s in spawn {
        e.spawn_entity(s);
    }
    let mut lamps = vec![];
    for (ent, j, conns, k) in lamp_ents {
        let id = e.spawn_entity(ent);
        lamps.push(Lamp { entity: id, junction: j, conns, color: k });
    }
    // During scene build the streaming radius is still zero. The new town's
    // roads and paint may be in the store until the first update. Collecting
    // against just the live list now drops their meshes for the first frame.
    if !e.settings.world_streaming || e.world.effective_radius > 0.0 {
        e.gc_generated_meshes();
    }
    let nl = lamps.len();
    with(|s| {
        if js.is_none() {
            s.lamps.clear();
        } else {
            let keep = js.clone().unwrap();
            s.lamps.retain(|l| !keep.contains(&l.junction));
        }
        s.lamps.extend(lamps);
        s.lamps_scanned = true;
    });
    json!({"marking_meshes": nm, "marking_triangles": tris, "signal_heads": heads, "lamps": nl})
}

fn lamp_color(k: u8, on: bool) -> [f32; 3] {
    let c = match k {
        0 => [1.0, 0.08, 0.05],
        1 => [1.0, 0.6, 0.05],
        _ => [0.1, 1.0, 0.35],
    };
    if on { c } else { [c[0] * 0.12, c[1] * 0.12, c[2] * 0.12] }
}

fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Every frame: advance actuated signals and set the lamps of the drawn signal heads.
pub fn step(e: &mut Engine) {
    let t = now(e);
    let b = body(e);
    let due = with(|s| {
        if s.nets.is_empty() || (t - s.last_step).abs() < 0.2 {
            return false;
        }
        s.last_step = t;
        true
    });
    if !due {
        return;
    }
    // after a scene load the lamps are found again from their data
    if !with(|s| s.lamps_scanned) {
        let found: Vec<Lamp> = e
            .scripts
            .ctx
            .borrow()
            .entities
            .iter()
            .filter_map(|x| {
                let d = x.data.get("roadnet_lamp")?;
                Some(Lamp { entity: x.id, junction: JunctionId(d.get("junction")?.as_u64()? as u32), conns: d.get("conns")?.as_array()?.iter().filter_map(|c| c.as_u64().map(|c| c as u16)).collect(), color: d.get("color")?.as_u64()? as u8 })
            })
            .collect();
        with(|s| {
            s.lamps = found;
            s.lamps_scanned = true;
        });
    }
    let states: Vec<(u32, bool, u8)> = with(|s| {
        let Some(net) = s.nets.get_mut(&b) else { return vec![] };
        net.update_signals(t);
        let net = &*net;
        s.lamps
            .iter()
            .map(|l| {
                let st = net.head_state(l.junction, &l.conns, t);
                let on = matches!((st, l.color), (SignalState::Red, 0) | (SignalState::Yellow, 1) | (SignalState::Green | SignalState::Permissive, 2));
                (l.entity, on, l.color)
            })
            .collect()
    });
    if states.is_empty() {
        return;
    }
    let mut c = e.scripts.ctx.borrow_mut();
    let idx: HashMap<u32, usize> = c.entities.iter().enumerate().map(|(k, x)| (x.id, k)).collect();
    for (id, on, k) in states {
        if let Some(&i) = idx.get(&id) {
            let ent = &mut c.entities[i];
            ent.color = lamp_color(k, on);
            ent.emissive = if on { 4.0 } else { 0.0 };
        }
    }
}

// ------------------------------------------------------------------ scenes

pub fn save(e: &Engine) -> Value {
    // (the network the towns got by themselves is made again from their plans)
    if crate::city_life::made_roads(e) {
        return json!({});
    }
    with(|s| serde_json::to_value(&s.nets).unwrap_or(Value::Null))
}

pub fn load(_e: &mut Engine, v: &Value) -> Result<(), String> {
    let mut nets: BTreeMap<String, RoadNetwork> = serde_json::from_value(v.clone()).map_err(|er| format!("roads: {er}"))?;
    for n in nets.values_mut() {
        n.rebuild_all();
        let ids: Vec<u32> = n.lots.iter().flatten().map(|l| l.id).collect();
        for id in ids {
            n.build_lot(id);
        }
    }
    with(|s| {
        s.nets = nets;
        s.lamps.clear();
        s.lamps_scanned = false;
    });
    Ok(())
}

// ------------------------------------------------------------------ tools

fn summary(net: &RoadNetwork) -> Value {
    serde_json::to_value(net.stats()).unwrap_or(Value::Null)
}

fn t_build(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let v = build(e, p)?;
    crate::city_life::roads_by_hand(e);
    Ok(v)
}

/// One network of every built town, city and highway network, for `city_life`.
pub fn build_all(e: &mut Engine) -> Result<Value, String> {
    build(e, &json!({"everything": true}))
}

fn build(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    let mut inputs: Vec<RoadInput> = vec![];
    let mut lots: Vec<LotDef> = vec![];
    let mut cfg = Config::default();
    let mut source = vec![];
    if let Some(name) = p.get("settlement").and_then(|v| v.as_str()) {
        // (a city is several plans: its districts and the roads between them)
        // and the roads that lead to its port, airport and works, or nobody could drive there
        let mut parts = crate::architect::agent::plans_of(name);
        let ways: Vec<String> = parts.iter().map(|p| format!("freight:{p}:")).collect();
        parts.extend(crate::architect::agent::plan_names().into_iter().filter(|n| ways.iter().any(|w| n.starts_with(w))));
        for part in parts {
            let Some(got) = crate::architect::agent::with_plan(&part, |plan| from_settlement(plan, &part)) else { continue };
            // the districts' streets say how the city is, the arterials have no buildings to tell from
            if inputs.is_empty() || !part.ends_with("/arterials") && !part.starts_with("freight:") {
                cfg = got.2;
            }
            inputs.extend(got.0);
            lots.extend(got.1);
        }
        if inputs.is_empty() {
            return Err(format!("no settlement plan or city named '{name}' (plan_settlement or plan_city first; get_plan lists them)"));
        }
        source.push(format!("settlement {name}"));
    }
    if let Some(name) = p.get("highways").and_then(|v| v.as_str()) {
        use crate::architect::highways::agent as hw;
        let (roads, plans, era, region) = hw::road_inputs(name).ok_or_else(|| format!("no highways named '{name}' (plan_highways first)"))?;
        cfg = Config { yellow_centre: crate::architect::kit::yellow_centre(&region), left_hand: crate::architect::kit::drives_left(&region), ..config_for_era(&era) };
        source.push(format!("highways {name}"));
        for plan in plans {
            if let Some((r, l, c)) = crate::architect::agent::with_plan(&plan, |p| from_settlement(p, &plan)) {
                cfg.allow(&c);
                source.push(format!("settlement {plan}"));
                inputs.extend(r);
                lots.extend(l);
            }
        }
        inputs.extend(roads);
    }
    let mut cities: Vec<Vec<String>> = vec![];
    if p.get("everything").is_some() {
        use crate::architect::{agent as store, highways::agent as hw};
        let (built, parts) = store::with_plans(|plans, cities| {
            (plans.iter().filter(|p| p.2).map(|p| (p.0.clone(), p.1.population)).collect::<Vec<_>>(), cities.iter().map(|c| c.1.clone()).collect::<Vec<_>>())
        });
        cities = parts;
        // the biggest place says on which side they drive
        let biggest = built.iter().max_by_key(|b| b.1).map(|b| b.0.clone());
        for (name, _) in &built {
            let Some((r, l, c)) = store::with_plan(name, |plan| from_settlement(plan, name)) else { continue };
            cfg.allow(&c);
            if Some(name) == biggest.as_ref() {
                (cfg.left_hand, cfg.yellow_centre) = (c.left_hand, c.yellow_centre);
            }
            inputs.extend(r);
            lots.extend(l);
        }
        for name in store::plan_names() {
            inputs.extend(hw::road_inputs(&name).map(|x| x.0).unwrap_or_default());
        }
        source.push(format!("{} towns and districts", built.len()));
    }
    if let Some(r) = p.get("roads") {
        let more: Vec<RoadInput> = serde_json::from_value(r.clone()).map_err(|er| format!("roads: {er} (each: {{points: [[x,z] or [x,y,z],...], class?, lanes?, oneway?, width?, speed_kmh?, sidewalk_m?, parking?, name?, bridges?, tunnels?}})"))?;
        source.push(format!("{} roads given", more.len()));
        inputs.extend(more);
    }
    if p.get("from_nav").and_then(|v| v.as_bool()).unwrap_or(false) {
        let b = body(e);
        let w = e.nav.worlds.get(&b).cloned().unwrap_or_default();
        let mut n = 0;
        for ed in w.roads.edges.iter().filter(|ed| ed.kind.vehicles && !ed.name.starts_with("rn:")) {
            let spec = crate::nav::world::RoadSpec { points: vec![w.roads.nodes[ed.a], w.roads.nodes[ed.b]], kind: Some(ed.kind.name.clone()), width: Some(ed.kind.width), speed: Some(ed.kind.speed), oneway: ed.oneway, bridge: ed.bridge, name: ed.name.clone() };
            inputs.push(class::from_nav(&spec));
            n += 1;
        }
        source.push(format!("{n} navigation road segments"));
    }
    if inputs.is_empty() {
        return Err("nothing to build from: pass settlement, highways, roads or from_nav: true".into());
    }
    if let Some(b) = p.get("left_hand").and_then(|v| v.as_bool()) {
        cfg.left_hand = b;
    }
    if let Some(b) = p.get("signals").and_then(|v| v.as_bool()) {
        cfg.signals = b;
        if b {
            // asked for by hand, whatever the year
            inputs.iter_mut().for_each(|r| r.year = None);
        }
    }
    if let Some(b) = p.get("parking").and_then(|v| v.as_bool()) {
        cfg.parking = b;
    }
    if let Some(b) = p.get("yellow_centre").and_then(|v| v.as_bool()) {
        cfg.yellow_centre = b;
    }
    let ground = |x: f32, z: f32| e.ground(x, z);
    let (mut net, rep) = RoadNetwork::from_inputs(&inputs, cfg, &ground);
    if net.config.parking {
        for l in lots {
            net.add_lot(l.centre, l.size, l.angle_deg, SpaceKind::Perpendicular, "car park", l.keepout);
            if let Some(Some(lot)) = net.lots.last_mut() {
                lot.painted = l.painted;
            }
        }
    }
    if let Some(name) = p.get("settlement").and_then(|v| v.as_str()) {
        cities.push(crate::architect::agent::plans_of(name));
    }
    net.density.areas = cities.iter().flat_map(|c| busy_areas(c)).collect();
    let ms = t0.elapsed().as_secs_f32() * 1000.0;
    let part = std::time::Instant::now();
    let check = net.check();
    let check_ms = part.elapsed().as_secs_f32() * 1000.0;
    let part = std::time::Instant::now();
    let nav = if p.get("nav").and_then(|v| v.as_bool()).unwrap_or(true) { sync_nav(e, &net, true) } else { Value::Null };
    let nav_ms = part.elapsed().as_secs_f32() * 1000.0;
    let part = std::time::Instant::now();
    let drawn = if p.get("draw").and_then(|v| v.as_bool()).unwrap_or(true) { draw(e, &net, None, true, None) } else { Value::Null };
    let draw_ms = part.elapsed().as_secs_f32() * 1000.0;
    let out = json!({"from": source, "stats": summary(&net), "build_ms": geom::r2(ms), "ms": {"check": check_ms.round(), "navigation": nav_ms.round(), "drawing": draw_ms.round()}, "report": rep, "check": {"ok": check.ok, "errors": check.errors.iter().take(10).collect::<Vec<_>>(), "warnings": check.warnings.len(), "largest_component": check.largest_component, "lanes": check.lanes}, "nav": nav, "drawn": drawn});
    put_net(e, net);
    Ok(out)
}

/// How busy the streets of each district of a city are: by the people who live and work there, a square kilometre. (One
/// town of a single plan has the ordinary traffic of its roads.)
fn busy_areas(parts: &[String]) -> Vec<traffic::DensityArea> {
    if parts.len() < 2 {
        return vec![];
    }
    let mut out = vec![];
    for part in parts.iter().filter(|p| !p.ends_with("/arterials")) {
        let area = crate::architect::agent::with_plan(part, |plan| {
            let jobs: f32 = plan.buildings.iter().map(|b| b.jobs as f32).sum();
            let km2 = std::f32::consts::PI * (plan.radius_m / 1000.0).powi(2);
            let people = (plan.population as f32 + jobs * 0.5) / km2.max(0.05);
            // 8,000 a square kilometre is an ordinary part of a town; three times the traffic in the densest centres
            traffic::DensityArea { centre: plan.centre, radius: plan.radius_m, scale: geom::r2((people / 8000.0).sqrt().clamp(0.6, 3.0)), class: String::new() }
        });
        out.extend(area.filter(|a| (a.scale - 1.0).abs() > 0.05));
    }
    out
}

fn lane_json(l: &Lane) -> Value {
    json!({"id": l.id, "dir": l.dir, "index": l.index, "width": l.width, "speed_limit": geom::r2(l.speed_limit), "length": geom::r2(l.length), "from_junction": l.from_junction.0, "to_junction": l.to_junction.0, "left": l.left, "right": l.right, "opposing": l.opposing, "overtaking": l.overtaking, "stop_line": l.stop_line.as_ref().map(|s| json!({"s": geom::r2(s.s), "control": s.control})), "structures": l.structures, "successors": l.successors, "predecessors": l.predecessors, "start": geom::v3(l.points[0]), "end": geom::v3(*l.points.last().unwrap())})
}

fn t_info(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let net = net_of(e)?;
    let t = now(e);
    if let Some(j) = p.get("junction").and_then(|v| v.as_u64()) {
        let j = net.junction(JunctionId(j as u32)).ok_or("no such junction")?;
        return Ok(json!({
            "id": j.id.0, "pos": geom::v3(j.pos), "kind": j.kind, "control": j.control, "control_override": j.control_override,
            "legs": j.legs.iter().map(|l| json!({"road": l.road.0, "name": net.road(l.road).map(|r| r.name.clone()), "rank": l.rank, "major": l.major, "control": l.control, "trim": geom::r2(l.trim), "crossing": l.crossing})).collect::<Vec<_>>(),
            "connectors": j.connectors.iter().map(|c| json!({"idx": c.id.idx, "from": c.from, "to": c.to, "movement": c.movement, "length": geom::r2(c.length), "speed_limit": geom::r2(c.speed_limit), "control": c.control, "priority": c.priority, "conflicts": c.conflicts.len(), "signal": net.signal_state(c.id, t), "grade_separated": c.grade_separated})).collect::<Vec<_>>(),
            "banned": j.banned, "crossings": j.crossings.iter().map(|x| json!({"idx": x.id.idx, "kind": x.kind, "road": x.road.0, "points": x.points.iter().map(|p| geom::v3(*p)).collect::<Vec<_>>(), "walk": net.crossing_state(x.id, t)})).collect::<Vec<_>>(),
            "signal": j.signal.as_ref().map(|s| s.describe()),
        }));
    }
    if let Some(r) = p.get("road").and_then(|v| v.as_u64()) {
        let r = net.road(RoadId(r as u32)).ok_or("no such road")?;
        return Ok(json!({"id": r.id.0, "name": r.name, "profile": r.profile, "a": r.a.0, "b": r.b.0, "length": geom::r2(r.length), "trim": r.trim, "source": r.source, "structures": r.structures, "lanes": r.lanes.iter().map(lane_json).collect::<Vec<_>>(), "sidewalks": r.sidewalks.len(), "crossings": r.crossings.len(), "parking": r.parking.len(), "density_now": geom::r2(net.density_on(r.id, e.settings.time_of_day))}));
    }
    if let Some(l) = p.get("lane") {
        let id: LaneId = serde_json::from_value(l.clone()).map_err(|er| format!("lane: {er} (use {{road, lane}})"))?;
        let l = net.lane(id).ok_or("no such lane")?;
        let mut v = lane_json(l);
        v["points"] = json!(l.points.iter().map(|p| geom::v3(*p)).collect::<Vec<_>>());
        return Ok(v);
    }
    if let Some(at) = p.get("near").and_then(p2) {
        let (l, s, d) = net.nearest_lane(at, None).ok_or("no lanes")?;
        let mut v = lane_json(net.lane(l).unwrap());
        v["s"] = json!(geom::r2(s));
        v["distance"] = json!(geom::r2(d));
        return Ok(v);
    }
    let mut v = json!({"stats": summary(&net), "config": net.config, "closures": net.closures, "density_scale": net.density.scale, "density_areas": net.density.areas});
    if p.get("list").and_then(|x| x.as_bool()).unwrap_or(false) {
        v["junctions"] = json!(net.junctions_iter().filter(|j| j.kind != Some(JunctionKind::Continuation)).map(|j| json!({"id": j.id.0, "pos": [geom::r2(j.pos.x), geom::r2(j.pos.z)], "kind": j.kind, "control": j.control, "legs": j.legs.len()})).collect::<Vec<_>>());
        v["roads"] = json!(net.roads_iter().map(|r| json!({"id": r.id.0, "name": r.name, "class": r.profile.class, "a": r.a.0, "b": r.b.0, "lanes": [r.profile.lanes_fwd, r.profile.lanes_back], "length": geom::r2(r.length)})).collect::<Vec<_>>());
    }
    Ok(v)
}

/// After an edit: redraw what changed and refresh navigation.
fn after_edit(e: &mut Engine, rb: &Rebuilt) -> Value {
    let net = match net_of(e) {
        Ok(n) => n,
        Err(_) => return Value::Null,
    };
    // roads whose markings show the touched junctions' stop lines and crossings
    let drawn = draw(e, &net, Some(&rb.roads), true, Some(&rb.junctions));
    let nav = sync_nav(e, &net, false);
    let total_j = net.junctions_iter().count();
    let total_r = net.roads_iter().count();
    json!({"rebuilt": {"junctions": rb.junctions.len(), "roads": rb.roads.len(), "of_junctions": total_j, "of_roads": total_r, "ms": geom::r2(rb.ms)}, "drawn": drawn, "nav": nav, "check_ok": net.check().ok})
}

fn control_of(s: &str) -> Result<Control, String> {
    Ok(match s {
        "none" | "uncontrolled" | "priority" => Control::None,
        "yield" | "give_way" => Control::Yield,
        "stop" => Control::Stop,
        "all_way_stop" | "allway" | "4way" => Control::AllWayStop,
        "signal" | "signals" | "lights" => Control::Signal,
        "roundabout" => Control::Roundabout,
        _ => return Err(format!("unknown control '{s}': none, yield, stop, all_way_stop, signal, roundabout")),
    })
}

const CONTROLS: &[&str] = &["none", "yield", "stop", "all_way_stop", "signal", "roundabout"];

fn t_create(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (x, z) = (fnum(p, "x").ok_or("x is required")?, fnum(p, "z").ok_or("z is required")?);
    let control = p.get("control").and_then(|v| v.as_str()).map(control_of).transpose()?;
    let (j, rb) = edit(e, |n| n.create_intersection(Vec2::new(x, z), control))?;
    let mut v = after_edit(e, &rb);
    v["junction"] = json!(j.0);
    Ok(v)
}

fn t_move(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let j = JunctionId(p.get("junction").and_then(|v| v.as_u64()).ok_or("junction is required")? as u32);
    let cur = net_of(e)?.junction(j).ok_or("no such junction")?.pos;
    let to = if let Some(by) = p.get("by").and_then(p2) {
        xz(cur) + by
    } else {
        Vec2::new(fnum(p, "x").ok_or("x and z (or by) are required")?, fnum(p, "z").ok_or("x and z (or by) are required")?)
    };
    let drape = p.get("drape").and_then(|v| v.as_bool()).unwrap_or(true);
    // sample the ground first (the engine cannot be borrowed under the network lock)
    let heights: HashMap<(i32, i32), f32> = HashMap::new();
    let _ = heights;
    let rb = if drape {
        let ptr: &Engine = e;
        let g = |x: f32, z: f32| ptr.ground(x, z);
        edit(ptr, |n| n.move_junction(j, to, Some(&g)))?
    } else {
        edit(e, |n| n.move_junction(j, to, None))?
    };
    let mut v = after_edit(e, &rb);
    v["junction"] = json!(j.0);
    v["moved_to"] = json!([geom::r2(to.x), geom::r2(to.y)]);
    Ok(v)
}

fn end_of(e: &Engine, v: Option<&Value>, what: &str) -> Result<End, String> {
    let v = v.ok_or_else(|| format!("{what} is required: a junction id or [x, z]"))?;
    if let Some(j) = v.as_u64() {
        return Ok(End::Junction(JunctionId(j as u32)));
    }
    let q = p2(v).ok_or_else(|| format!("{what}: a junction id or [x, z]"))?;
    Ok(End::Point(Vec3::new(q.x, e.ground(q.x, q.y), q.y)))
}

fn t_add_road(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let a = end_of(e, p.get("from"), "from")?;
    let b = end_of(e, p.get("to"), "to")?;
    let via: Vec<Vec3> = p.get("via").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(p2).map(|q| Vec3::new(q.x, e.ground(q.x, q.y), q.y)).collect()).unwrap_or_default();
    let mut input: RoadInput = serde_json::from_value(p.clone()).map_err(|er| format!("{er}"))?;
    input.points.clear();
    let ptr: &Engine = e;
    let g = |x: f32, z: f32| ptr.ground(x, z);
    let (rid, rb) = edit(ptr, |n| n.add_road(a, b, &via, &input, &g))?;
    let mut v = after_edit(e, &rb);
    v["road"] = json!(rid.0);
    Ok(v)
}

fn t_remove_road(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let r = RoadId(p.get("road").and_then(|v| v.as_u64()).ok_or("road is required")? as u32);
    let rb = edit(e, |n| n.remove_road(r))?;
    remove_tagged(e, |x| x.tags.iter().any(|t| *t == format!("roadnet:road:{}", r.0)));
    Ok(after_edit(e, &rb))
}

fn t_set_signal(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if let Some(w) = p.get("green_wave") {
        let js: Vec<JunctionId> = w.get("junctions").and_then(|v| v.as_array()).ok_or("green_wave.junctions: a list of junction ids in order")?.iter().filter_map(|v| v.as_u64()).map(|v| JunctionId(v as u32)).collect();
        let speed = w.get("speed_kmh").and_then(|v| v.as_f64()).unwrap_or(50.0) as f32 / 3.6;
        let offs = edit(e, |n| n.green_wave(&js, speed))?;
        return Ok(json!({"green_wave": offs.iter().map(|(j, o)| json!({"junction": j.0, "offset_s": o})).collect::<Vec<_>>()}));
    }
    let j = JunctionId(p.get("junction").and_then(|v| v.as_u64()).ok_or("junction is required")? as u32);
    let control = p.get("control").and_then(|v| v.as_str()).map(control_of).transpose()?;
    let mut cfg = net_of(e)?.junction(j).ok_or("no such junction")?.signal_config.clone().unwrap_or_default();
    let mut any = false;
    if let Some(m) = p.get("mode").and_then(|v| v.as_str()) {
        cfg.mode = match m {
            "fixed" => SignalMode::Fixed,
            "actuated" => SignalMode::Actuated,
            _ => return Err("mode: fixed or actuated".into()),
        };
        any = true;
    }
    macro_rules! opt {
        ($k:literal, $f:ident) => {
            if let Some(v) = fnum(p, $k) {
                cfg.$f = Some(v);
                any = true;
            }
        };
    }
    opt!("cycle_s", cycle_s);
    opt!("yellow_s", yellow_s);
    opt!("all_red_s", all_red_s);
    opt!("min_green_s", min_green_s);
    opt!("max_green_s", max_green_s);
    opt!("gap_s", gap_s);
    if let Some(v) = fnum(p, "offset_s") {
        cfg.offset_s = v;
        any = true;
    }
    if let Some(g) = p.get("greens").and_then(|v| v.as_array()) {
        cfg.greens = Some(g.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect());
        any = true;
    }
    if let Some(b) = p.get("protected_turns").and_then(|v| v.as_bool()) {
        cfg.protected_turns = Some(b);
        any = true;
    }
    if let Some(b) = p.get("pedestrian_phase").and_then(|v| v.as_bool()) {
        cfg.pedestrian_phase = Some(b);
        any = true;
    }
    if p.get("reset").and_then(|v| v.as_bool()).unwrap_or(false) {
        cfg = Default::default();
        any = true;
    }
    let rb = edit(e, |n| n.set_signal(j, control, if any { Some(cfg) } else { None }))?;
    let mut v = after_edit(e, &rb);
    let net = net_of(e)?;
    v["signal"] = net.junction(j).and_then(|x| x.signal.as_ref()).map(|s| s.describe()).unwrap_or(Value::Null);
    v["control"] = json!(net.junction(j).and_then(|x| x.control));
    Ok(v)
}

fn t_signal_timing(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let net = net_of(e)?;
    let j = JunctionId(p.get("junction").and_then(|v| v.as_u64()).ok_or("junction is required")? as u32);
    let t = p.get("t").and_then(|v| v.as_f64()).unwrap_or(now(e));
    let jn = net.junction(j).ok_or("no such junction")?;
    let s = jn.signal.as_ref().ok_or_else(|| format!("junction {} is not signalled (control {:?}); set_signal {{junction, control: \"signal\"}}", j.0, jn.control))?;
    let mut d = s.describe();
    d["t"] = json!(t);
    d["states"] = json!(jn.connectors.iter().map(|c| json!({"connector": c.id.idx, "from_road": c.from.road, "movement": c.movement, "state": net.signal_state(c.id, t)})).collect::<Vec<_>>());
    d["walk"] = json!(jn.crossings.iter().map(|x| json!({"crossing": x.id.idx, "state": net.crossing_state(x.id, t)})).collect::<Vec<_>>());
    d["violations"] = json!(s.violations(jn));
    Ok(d)
}

fn target_of(p: &Value) -> Result<Option<ClosureTarget>, String> {
    if let Some(r) = p.get("road").and_then(|v| v.as_u64()) {
        return Ok(Some(ClosureTarget::Road(RoadId(r as u32))));
    }
    if let Some(l) = p.get("lane") {
        let id: LaneId = serde_json::from_value(l.clone()).map_err(|er| format!("lane: {er} (use {{road, lane}})"))?;
        return Ok(Some(ClosureTarget::Lane(id)));
    }
    if let Some(j) = p.get("junction").and_then(|v| v.as_u64()) {
        return Ok(Some(ClosureTarget::Junction(JunctionId(j as u32))));
    }
    Ok(None)
}

fn t_close(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let target = target_of(p)?.ok_or("give road, lane {road, lane} or junction")?;
    let t = now(e);
    let window = match (p.get("from_s").and_then(|v| v.as_f64()), p.get("seconds").and_then(|v| v.as_f64()), p.get("to_s").and_then(|v| v.as_f64())) {
        (None, None, None) => None,
        (f, d, to) => {
            let a = f.unwrap_or(t);
            Some([a, to.unwrap_or(a + d.unwrap_or(3600.0))])
        }
    };
    let physical = p.get("physical").and_then(|v| v.as_bool()).unwrap_or(false);
    let reason = p.get("reason").and_then(|v| v.as_str()).unwrap_or("closed").to_string();
    let id = edit(e, |n| {
        let ok = match target {
            ClosureTarget::Road(r) => n.road(r).is_some(),
            ClosureTarget::Lane(l) => n.lane(l).is_some(),
            ClosureTarget::Junction(j) => n.junction(j).is_some(),
        };
        if !ok {
            return Err("no such road, lane or junction".to_string());
        }
        Ok(n.close(target, window, physical, &reason))
    })?;
    Ok(json!({"closure": id, "target": target, "window": window, "physical": physical, "now": t}))
}

fn t_reopen(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let all = p.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
    let id = p.get("id").and_then(|v| v.as_u64()).map(|v| v as u32);
    let target = target_of(p)?;
    let n = edit(e, |n| {
        if all {
            let k = n.closures.len();
            n.closures.clear();
            return Ok(k);
        }
        if id.is_none() && target.is_none() {
            return Err("give id, road, lane, junction or all: true".to_string());
        }
        Ok(n.reopen(id, target))
    })?;
    Ok(json!({"reopened": n}))
}

fn t_add_parking(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (x, z) = (fnum(p, "x").ok_or("x is required")?, fnum(p, "z").ok_or("z is required")?);
    let size = Vec2::new(fnum(p, "width").unwrap_or(40.0), fnum(p, "depth").unwrap_or(32.0));
    let angle = fnum(p, "angle_deg").unwrap_or(0.0);
    let kind = match p.get("kind").and_then(|v| v.as_str()).unwrap_or("perpendicular") {
        "angled" => SpaceKind::Angled,
        _ => SpaceKind::Perpendicular,
    };
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or("car park").to_string();
    let y = e.ground(x, z);
    let id = edit(e, |n| Ok(n.add_lot(Vec3::new(x, y, z), size, angle, kind, &name, vec![])))?;
    let net = net_of(e)?;
    let lot = net.lots[id as usize].as_ref().unwrap();
    let drawn = draw(e, &net, Some(&[]), true, Some(&[]));
    Ok(json!({"lot": id, "spaces": lot.spaces.len(), "entry_lane": lot.entry_lane, "entry": lot.entry.iter().map(|p| geom::v3(*p)).collect::<Vec<_>>(), "drawn": drawn}))
}

fn t_list_parking(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let net = net_of(e)?;
    let free_only = p.get("free_only").and_then(|v| v.as_bool()).unwrap_or(false);
    let limit = p.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
    let list: Vec<(&ParkingSpace, bool)> = match (fnum(p, "x"), fnum(p, "z")) {
        (Some(x), Some(z)) => net.parking_near(Vec2::new(x, z), fnum(p, "radius").unwrap_or(150.0)),
        _ => net.spaces_iter().map(|s| (s, net.occupancy.contains_key(&s.id))).collect(),
    };
    let total = list.len();
    let spaces: Vec<Value> = list.into_iter().filter(|(_, taken)| !free_only || !taken).take(limit).map(|(s, taken)| json!({"id": s.id, "kind": s.kind, "pos": geom::v3(s.pos), "heading_deg": geom::r2(s.heading.x.atan2(-s.heading.y).to_degrees()), "length": s.length, "width": s.width, "lane": s.lane, "lane_s": geom::r2(s.lane_s), "taken": taken})).collect();
    Ok(json!({"total": total, "kerbside": net.roads_iter().map(|r| r.parking.len()).sum::<usize>(), "lots": net.lots.iter().flatten().map(|l| json!({"id": l.id, "name": l.name, "spaces": l.spaces.len(), "entry_lane": l.entry_lane})).collect::<Vec<_>>(), "spaces": spaces}))
}

fn t_route(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let net = net_of(e)?;
    let from = p.get("from").and_then(p2).unwrap_or_else(|| {
        let l = e.player_local();
        Vec2::new(l.x as f32, l.z as f32)
    });
    let to = p.get("to").and_then(p2).ok_or("to is required: [x, z]")?;
    let opt = RouteOptions { emergency: p.get("emergency").and_then(|v| v.as_bool()).unwrap_or(false), depart: p.get("depart").and_then(|v| v.as_f64()).unwrap_or(now(e)), ..Default::default() };
    let heading = p.get("heading_deg").and_then(|v| v.as_f64()).map(|d| {
        let r = (d as f32).to_radians();
        Vec2::new(r.sin(), -r.cos())
    });
    let r = net.route_points(from, to, heading, &opt)?;
    let step = (r.points.len() / 200).max(1);
    let pts: Vec<[f32; 3]> = r.points.iter().step_by(step).map(|q| geom::v3(*q)).collect();
    if p.get("show").and_then(|v| v.as_bool()).unwrap_or(false) {
        remove_tagged(e, |x| x.tags.iter().any(|t| t == "roadnet:route"));
        let home = if e.frame_body == e.cosmos.home { String::new() } else { body(e) };
        let mut acc = 0.0;
        for w in r.points.windows(2) {
            acc += w[0].distance(w[1]);
            if acc >= 8.0 {
                acc = 0.0;
                e.spawn_entity(Entity { mesh: "sphere".into(), position: [w[1].x, w[1].y + 0.6, w[1].z], scale: [0.5; 3], color: if opt.emergency { [1.0, 0.1, 0.1] } else { [0.1, 0.5, 1.0] }, emissive: 1.0, tags: vec!["roadnet:route".into()], body: home.clone(), ..Default::default() });
            }
        }
    }
    Ok(json!({"length_m": geom::r2(r.length), "time_s": geom::r2(r.time_s), "emergency": r.emergency, "red_lights_passed": r.red_lights_passed, "signal_wait_s": geom::r2(r.signal_wait_s), "lanes": r.lanes, "steps": r.steps.iter().map(|s| json!({"kind": s.kind, "lane": s.lane, "connector": s.connector, "s0": geom::r2(s.s0), "s1": geom::r2(s.s1), "arrive": geom::r2(s.arrive as f32), "wait_s": geom::r2(s.wait_s), "passes_red": s.passes_red})).collect::<Vec<_>>(), "points": pts}))
}

fn t_density(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let hour = e.settings.time_of_day;
    edit(e, |n| {
        if let Some(s) = fnum(p, "scale") {
            if p.get("area").is_none() {
                n.density.scale = s.max(0.0);
            }
        }
        if let Some(c) = p.get("class").and_then(|v| v.as_str()) {
            let c = class::canonical_name(c, None, None, None).replace("avenue", "main");
            if let Some(h) = p.get("hourly").and_then(|v| v.as_array()) {
                let v: Vec<f32> = h.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect();
                if v.len() != 24 {
                    return Err(format!("hourly needs 24 values (vehicles per hour per lane for hours 0-23), got {}", v.len()));
                }
                n.density.classes.insert(c.clone(), v);
            } else if let Some(pk) = fnum(p, "peak") {
                n.density.classes.insert(c.clone(), traffic::DAY_SHAPE.iter().map(|s| s * pk).collect());
            }
        }
        if let Some(a) = p.get("area") {
            let centre = a.get("center").or(a.get("centre")).and_then(p2).ok_or("area.center: [x, z]")?;
            let radius = a.get("radius").and_then(|v| v.as_f64()).unwrap_or(300.0) as f32;
            let scale = a.get("scale").and_then(|v| v.as_f64()).map(|v| v as f32).or(fnum(p, "scale")).unwrap_or(1.0);
            let class = a.get("class").and_then(|v| v.as_str()).unwrap_or("").to_string();
            n.density.areas.push(traffic::DensityArea { centre: centre.to_array(), radius, scale, class });
        }
        if p.get("reset").and_then(|v| v.as_bool()).unwrap_or(false) {
            n.density = DensityProfile::default();
        }
        // signal splits follow demand
        let js: Vec<JunctionId> = n.junctions_iter().filter(|j| j.signal.is_some()).map(|j| j.id).collect();
        for j in js {
            n.rebuild_signal(j);
        }
        let now: BTreeMap<String, f32> = n.density.classes.keys().map(|k| (k.clone(), geom::r2(n.density.at(k, hour, Vec2::ZERO)))).collect();
        Ok(json!({"hour": hour, "vehicles_per_hour_per_lane_now": now, "scale": n.density.scale, "areas": n.density.areas}))
    })
}

fn t_check(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let net = net_of(e)?;
    let r = net.check();
    let mut v = serde_json::to_value(&r).unwrap_or(Value::Null);
    if let Some(a) = v.get_mut("errors").and_then(|x| x.as_array_mut()) {
        a.truncate(40);
    }
    if let Some(a) = v.get_mut("warnings").and_then(|x| x.as_array_mut()) {
        a.truncate(40);
    }
    v["stats"] = summary(&net);
    v["clashes"] = crate::architect::agent::world_clashes();
    Ok(v)
}

fn t_turn_rule(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let j = JunctionId(p.get("junction").and_then(|v| v.as_u64()).ok_or("junction is required")? as u32);
    let from = RoadId(p.get("from_road").and_then(|v| v.as_u64()).ok_or("from_road is required")? as u32);
    let to = RoadId(p.get("to_road").and_then(|v| v.as_u64()).ok_or("to_road is required")? as u32);
    let allow = p.get("allow").and_then(|v| v.as_bool()).unwrap_or(false);
    let rb = edit(e, |n| {
        let jn = n.junction(j).ok_or("no such junction")?;
        if !jn.legs.iter().any(|l| l.road == from) || !jn.legs.iter().any(|l| l.road == to) {
            return Err(format!("roads {} and {} must both meet at junction {}", from.0, to.0, j.0));
        }
        n.turn_rules.retain(|t| !(t.junction == j && t.from == from && t.to == to));
        n.turn_rules.push(TurnRule { junction: j, from, to, allow });
        Ok(n.rebuild(&[j]))
    })?;
    Ok(after_edit(e, &rb))
}

fn t_clear(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let b = body(e);
    let had = with(|s| s.nets.remove(&b).is_some());
    let n = remove_tagged(e, |x| x.tags.iter().any(|t| t == "roadnet" || t.starts_with("roadnet:")));
    let w = std::sync::Arc::make_mut(e.nav.worlds.entry(b).or_default());
    w.roads.edges.retain(|ed| !ed.name.starts_with("rn:"));
    w.roads.rebuild();
    w.reindex();
    e.gc_generated_meshes();
    with(|s| s.lamps.clear());
    Ok(json!({"removed_network": had, "removed_entities": n}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, vec2, Tool};
    const KINDS: &[&str] = &["perpendicular", "angled"];
    vec![
        Tool::new("road_network_build", "roads", "Build the lane-level road network from an architect settlement plan, road polylines and/or the navigation roads: junctions where roads meet or cross, lanes by direction, connectors for every allowed turn, conflicts, control (signals, stop/yield signs, roundabouts, interchange ramps), sidewalks, crossings and parking. Replaces this body's network, draws markings and signal heads, and gives navigation the roads and sidewalks. See docs/ROADS.md.")
            .param(string("settlement", "Name of a stored architect plan (plan_settlement) whose roads and car parks to use; its era decides signals, signs and parking."))
            .param(string("highways", "Name of a highway network (plan_highways): its roads, and the streets of every place it joins."))
            .param(arr("roads", "Road polylines: [{points: [[x,z] or [x,y,z], ...], class?: motorway|highway|main|avenue|street|lane|track|path, lanes?, lanes_forward?, lanes_backward?, oneway?, width?, speed_kmh?, sidewalk_m?, parking?, name?, surface?, bridges?: [[from_m, to_m]], tunnels?}]."))
            .param(boolean("from_nav", "Also use the vehicle roads already in navigation (nav_add)."))
            .param(boolean("left_hand", "Left-hand traffic (default: as the settlement's region drives; false for given roads)."))
            .param(boolean("signals", "Allow traffic signals and stop signs (default true; false for pre-modern settlements)."))
            .param(boolean("parking", "Kerbside and lot parking (default true)."))
            .param(boolean("yellow_centre", "Yellow centre lines (default: on in the Americas)."))
            .param(boolean("draw", "Draw markings and signal heads (default true)."))
            .param(boolean("nav", "Send roads, sidewalks and crossings to navigation (default true)."))
            .returns("{from, stats: {roads, junctions, intersections, lanes, lane_km, connectors, conflicts, signals, crossings, parking_spaces, ...}, build_ms, report, check, nav, drawn}")
            .run(t_build),
        Tool::new("road_network_info", "roads", "The road network: counts, or one junction (legs, connectors with their signal state, banned turns, crossings, signal plan), one road (profile, lanes), one lane (with its polyline), the lane nearest a point, or lists of junctions and roads.")
            .param(int("junction", "Junction id.").min(0.0))
            .param(int("road", "Road id.").min(0.0))
            .param(obj("lane", "Lane id {road, lane}."))
            .param(vec2("near", "[x, z]: the nearest lane."))
            .param(boolean("list", "List junctions (not continuations) and roads."))
            .run(t_info),
        Tool::new("create_intersection", "roads", "Make a junction at a point on a road (or where two roads cross): the road is split there and the junction gets lanes, connectors and control. An existing junction within 4 m is reused (and its control set).")
            .param(num("x", "X of the point.").req())
            .param(num("z", "Z of the point.").req())
            .param(string("control", "Force the control.").choices(CONTROLS))
            .returns("{junction, rebuilt, drawn, nav, check_ok}")
            .run(t_create),
        Tool::new("move_intersection", "roads", "Move a junction. The roads meeting there bend to follow and are rebuilt with their lanes, connectors, signals, crossings, parking, markings and navigation; only the junction, its neighbours and their roads are rebuilt.")
            .param(int("junction", "Junction id.").req().min(0.0))
            .param(num("x", "New X."))
            .param(num("z", "New Z."))
            .param(vec2("by", "Move by [dx, dz] instead."))
            .param(boolean("drape", "Re-drape the moved stretches on the ground (default true)."))
            .returns("{junction, moved_to, rebuilt: {junctions, roads, of_junctions, of_roads, ms}, drawn, nav, check_ok}")
            .run(t_move),
        Tool::new("add_road", "roads", "Add a road between two junctions or points (a point on a road splits it into a junction; elsewhere a dead end), with the class and cross-section given. Rebuilds the ends incrementally.")
            .param(any("from", "Junction id or [x, z].").req())
            .param(any("to", "Junction id or [x, z].").req())
            .param(arr("via", "Points [[x, z], ...] in between."))
            .param(string("class", "motorway, highway, main, avenue, street (default), lane, track or path."))
            .param(int("lanes", "Total traffic lanes.").range(0.0, 16.0))
            .param(boolean("oneway", "One way from 'from' to 'to'."))
            .param(num("speed_kmh", "Speed limit.").range(5.0, 250.0))
            .param(num("sidewalk_m", "Sidewalk width each side.").range(0.0, 10.0))
            .param(boolean("parking", "Kerbside parking."))
            .param(string("name", "Name."))
            .returns("{road, rebuilt, drawn, nav, check_ok}")
            .run(t_add_road),
        Tool::new("remove_road", "roads", "Remove a road from the network (junctions left with no road go too).")
            .param(int("road", "Road id.").req().min(0.0))
            .run(t_remove_road),
        Tool::new("set_signal", "roads", "Set how a junction is controlled and its signal timing: control (signal, stop, yield, all_way_stop, roundabout, none), fixed or actuated mode, cycle, greens per phase, offset, yellow, all-red, protected turns, an exclusive pedestrian phase. Or coordinate a corridor with green_wave. Settings survive rebuilds and are saved.")
            .param(int("junction", "Junction id.").min(0.0))
            .param(string("control", "Junction control.").choices(CONTROLS))
            .param(string("mode", "fixed or actuated.").choices(&["fixed", "actuated"]))
            .param(num("cycle_s", "Cycle length; greens are scaled to fit.").range(10.0, 300.0))
            .param(arr("greens", "Green seconds per phase, in order (signal_timing lists the phases)."))
            .param(num("offset_s", "Offset of the cycle (green waves).").range(0.0, 300.0))
            .param(num("yellow_s", "Yellow time.").range(2.0, 8.0))
            .param(num("all_red_s", "All-red time.").range(0.0, 6.0))
            .param(boolean("protected_turns", "Separate protected phases for turns across traffic."))
            .param(boolean("pedestrian_phase", "An exclusive phase when only people cross."))
            .param(num("min_green_s", "Actuated: shortest green.").range(1.0, 120.0))
            .param(num("max_green_s", "Actuated: longest green.").range(1.0, 300.0))
            .param(num("gap_s", "Actuated: a phase ends when nobody has called for this long.").range(0.5, 30.0))
            .param(boolean("reset", "Back to the planned timing."))
            .param(obj("green_wave", "{junctions: [ids in order], speed_kmh}: one common cycle and offsets so platoons meet green."))
            .returns("{rebuilt, signal: {mode, cycle_s, offset_s, phases}, control} | {green_wave}")
            .run(t_set_signal),
        Tool::new("signal_timing", "roads", "A signalled junction's phases and what every connector and crossing shows now (or at time t), plus any conflicting greens (should be none).")
            .param(int("junction", "Junction id.").req().min(0.0))
            .param(num("t", "Simulation time in seconds (default now)."))
            .run(t_signal_timing),
        Tool::new("close_road", "roads", "Close a road, one lane or a junction, now or for a time window. Routing and the connectors offered to traffic respect it; emergency vehicles ignore closures that are not physical.")
            .param(int("road", "Road id.").min(0.0))
            .param(obj("lane", "Lane id {road, lane}."))
            .param(int("junction", "Junction id.").min(0.0))
            .param(num("from_s", "Window start, simulation seconds (default now when a window is given)."))
            .param(num("to_s", "Window end, simulation seconds."))
            .param(num("seconds", "Window length from its start (default 3600 when from_s is given).").min(0.0))
            .param(boolean("physical", "Blocked for everyone, emergency vehicles too (a collapse or crash)."))
            .param(string("reason", "Why (roadworks, event, crash...)."))
            .returns("{closure, target, window, physical, now}")
            .run(t_close),
        Tool::new("reopen_road", "roads", "Lift a closure by id, every closure of a road, lane or junction, or all of them.")
            .param(int("id", "Closure id.").min(0.0))
            .param(int("road", "Road id.").min(0.0))
            .param(obj("lane", "Lane id {road, lane}."))
            .param(int("junction", "Junction id.").min(0.0))
            .param(boolean("all", "Every closure."))
            .run(t_reopen),
        Tool::new("add_parking", "roads", "Add a parking lot: bays (perpendicular, or angled at 60 degrees) along aisles, kept clear of lanes and kerbside bays, entered from the nearest lane.")
            .param(num("x", "Centre X.").req())
            .param(num("z", "Centre Z.").req())
            .param(num("width", "Size along the aisles, metres (default 40).").range(8.0, 1000.0))
            .param(num("depth", "Size across the aisles (default 32).").range(8.0, 1000.0))
            .param(num("angle_deg", "Direction of the aisles: they run along (cos a, -sin a), 0 = east, 90 = north.").range(-360.0, 360.0))
            .param(string("kind", "perpendicular (default) or angled.").choices(KINDS))
            .param(string("name", "Name."))
            .returns("{lot, spaces, entry_lane, entry, drawn}")
            .run(t_add_parking),
        Tool::new("list_parking", "roads", "Parking spaces (kerbside and in lots) near a point or everywhere, with pose, size, the lane to leave and whether each is taken.")
            .param(num("x", "Near this X."))
            .param(num("z", "Near this Z."))
            .param(num("radius", "Search radius (default 150).").min(1.0))
            .param(boolean("free_only", "Only free spaces."))
            .param(int("limit", "Most spaces to list (default 50).").range(1.0, 5000.0))
            .run(t_list_parking),
        Tool::new("route_vehicle", "roads", "Lane-level route for a vehicle: A* over lanes and connectors with turn costs, stop and give-way delays, waits at red lights (read at the times the car gets there), lane changes and closures. emergency: may pass red lights, ignores non-physical closures, uses the opposing lane past a physical lane closure.")
            .param(vec2("from", "[x, z] start (default the player)."))
            .param(vec2("to", "[x, z] destination.").req())
            .param(num("heading_deg", "Heading at the start (picks the side of the road): 0 north, 90 east."))
            .param(boolean("emergency", "Emergency vehicle rules."))
            .param(num("depart", "Departure time, simulation seconds (default now)."))
            .param(boolean("show", "Mark the route with spheres."))
            .returns("{length_m, time_s, red_lights_passed, signal_wait_s, lanes, steps, points}")
            .run(t_route),
        Tool::new("set_traffic_density", "roads", "Traffic density in vehicles per hour per lane: a class's 24 hourly values or its peak (scaled over a typical day), a scale for everything, or a multiplier for an area. Signal splits follow.")
            .param(string("class", "motorway, highway, main, street, lane, track."))
            .param(arr("hourly", "24 values for hours 0-23."))
            .param(num("peak", "Peak value; the day follows a typical two-peak shape.").min(0.0))
            .param(num("scale", "Multiplier for everything (or for the area).").min(0.0))
            .param(obj("area", "{center: [x, z], radius, scale, class?}: a multiplier inside a circle."))
            .param(boolean("reset", "Back to the defaults."))
            .run(t_density),
        Tool::new("road_network_check", "roads", "Validate the road network: lanes with no way on or that cannot be entered, one-way dead ends, the strongly connected part of the lane graph, connectors that cross badly or kink, conflicting signal greens, streets that end in the open, roads that change their width in one step, overlapping parking, walking graph pieces. `clashes` lists what is wrong with the streets and highways of everything that is built, in and between towns (buildings on roads, kerbs across lanes, doubled roads, steps, loose ends, jumps in width); a clean world has a count of 0.")
            .returns("{ok, errors, warnings, lanes, largest_component, components, dead_end_lanes, unreachable_lanes, bad_connectors, signal_violations, parking_overlaps, walk_components, open_ends, width_steps, stats, clashes: {count, kinds, first: [{kind, pos, length_m, what}]}}")
            .run(t_check),
        Tool::new("set_turn_rule", "roads", "Allow or ban every movement from one road to another at a junction (a turn restriction, or allowing a U-turn the defaults ban).")
            .param(int("junction", "Junction id.").req().min(0.0))
            .param(int("from_road", "Road traffic comes from.").req().min(0.0))
            .param(int("to_road", "Road traffic goes to.").req().min(0.0))
            .param(boolean("allow", "true allows, false bans (default)."))
            .run(t_turn_rule),
        Tool::new("road_network_clear", "roads", "Remove this body's road network, its markings and signal heads, and its roads and walkways from navigation.")
            .run(t_clear),
    ]
}
