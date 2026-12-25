//! The vehicle editor's agent API and the glue that runs tuning, lights, dashboard, profiles and engine
//! sound on spawned vehicles. The visual editor (later) calls the same tools.
//!
//! Hooks from world.rs: `spawn_tuning` / `spawn_paints` / `Extra::new` / `on_spawn` while spawning,
//! `pre_step` and `post_step` around each simulation frame, `lamp_mask` when drawing, `control` from
//! `vehicle_control`, `extend_state` for `vehicle_state`, `save_vehicle` for scenes. engine.rs calls `lights`
//! for the local lights and audio.rs `engine_sound`.

use super::dash::{self, Gauges};
use super::flex::{self, Finish};
use super::lights::{self, Lamp, LightState};
use super::profiles::{self, FlightControls};
use super::seats;
use super::sim::{PhysicsCfg, Sim};
use super::tuning::{self, Live, Tuning};
use super::world::Vehicle;
use crate::engine::Engine;
use glam::{DMat3, DVec3};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// The editor's state on a spawned vehicle.
pub struct Extra {
    pub live: Live,
    pub lights: LightState,
    pub lamps: Vec<Lamp>,
    pub flight: FlightControls,
    pub gauges: Gauges,
    pub profile: profiles::Report,
    /// centre (vehicle space, at rest) of each drawn mesh, for seats and pedals
    pub meshes: HashMap<String, DVec3>,
}

impl Extra {
    pub fn new(def: &super::def::VehicleDef, sim: &Sim, vis: &flex::Visual) -> Extra {
        Extra { live: Live::new(def, sim), lights: LightState::new(), lamps: lights::lamps(def), flight: FlightControls::default(), gauges: Gauges::default(), profile: Default::default(), meshes: mesh_centres(vis) }
    }
}

fn mesh_centres(vis: &flex::Visual) -> HashMap<String, DVec3> {
    vis.chunks
        .iter()
        .filter(|c| !c.verts.is_empty())
        .map(|c| (c.name.clone(), c.verts.iter().map(|v| glam::Vec3::from(v.pos).as_dvec3()).sum::<DVec3>() / c.verts.len() as f64))
        .collect()
}

/// The folder named tunings are kept in (beside the engine, like saves/ and scenes/).
pub fn tunings_dir() -> PathBuf {
    std::env::var_os("AUTBOT_TUNINGS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("tunings"))
}

fn tuning_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    crate::savegame::check_slot(name).map_err(|e| e.replace("slot name", "tuning name"))?;
    Ok(dir.join(format!("{name}.json")))
}

pub fn save_file(dir: &Path, name: &str, t: &Tuning) -> Result<PathBuf, String> {
    let path = tuning_path(dir, name)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut t = t.clone();
    t.name = name.to_string();
    let text = serde_json::to_string_pretty(&t.to_json()).map_err(|e| e.to_string())?;
    crate::robust::write_atomic(&path, text)?;
    Ok(path)
}

pub fn load_file(dir: &Path, name: &str) -> Result<Tuning, String> {
    let path = tuning_path(dir, name)?;
    let text = std::fs::read_to_string(&path).map_err(|_| format!("no tuning '{name}' in {} (list_tunings shows them)", dir.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let t = Tuning::from_json(&v)?;
    t.check()?;
    Ok(t)
}

pub fn list_files(dir: &Path) -> Vec<Value> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                let t = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
                let sections: Vec<&String> = t.as_object().map(|o| o.keys().filter(|k| *k != "name" && *k != "description").collect()).unwrap_or_default();
                out.push(json!({"name": name, "description": t.get("description"), "sections": sections}));
            }
        }
    }
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    out
}

/// A tuning from a spawn's `tuning` field: a saved name or an object.
pub fn spawn_tuning(p: &Value) -> Result<Option<Tuning>, String> {
    match p.get("tuning") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(n)) => load_file(&tunings_dir(), n).map(Some),
        Some(v @ Value::Object(_)) => {
            let t = Tuning::from_json(v)?;
            t.check()?;
            Ok(Some(t))
        }
        Some(_) => Err("tuning: a saved tuning's name or a tuning object".into()),
    }
}

/// jbeam variables a tuning sets, for assembling.
pub fn spawn_vars(t: Option<&Tuning>) -> BTreeMap<String, f64> {
    t.and_then(|t| t.vars.clone()).unwrap_or_default()
}

/// Paints and finishes to draw a new vehicle with.
pub fn spawn_paints(t: Option<&Tuning>, paints: Vec<[f32; 4]>) -> (Vec<[f32; 4]>, Vec<Finish>) {
    let Some(t) = t.filter(|t| t.paint.is_some()) else { return (paints, vec![]) };
    let mut tmp_live_paint = t.paint.clone().unwrap_or_default();
    let mut slots: Vec<tuning::PaintSlot> = tmp_live_paint.slots.take().filter(|s| !s.is_empty()).unwrap_or_else(|| paints.iter().map(|c| tuning::PaintSlot { color: tuning::linear_hex(*c), ..Default::default() }).collect());
    if let Some(pr) = tmp_live_paint.preset.as_deref().and_then(tuning::paint_preset) {
        if slots.is_empty() { slots.push(pr) } else { slots[0] = pr }
    }
    finish_of(&slots)
}

fn finish_of(slots: &[tuning::PaintSlot]) -> (Vec<[f32; 4]>, Vec<Finish>) {
    (
        slots.iter().map(|s| tuning::hex_linear(&s.color).unwrap_or([0.5, 0.5, 0.5, 1.0])).collect(),
        slots.iter().map(|s| Finish { metallic: s.metallic as f32, roughness: s.roughness as f32, clearcoat: s.clearcoat as f32 }).collect(),
    )
}

/// After a vehicle is in the list: apply its spawn tuning and lights. Returns what was applied.
pub fn on_spawn(e: &mut Engine, id: u32, t: Option<Tuning>, p: &Value) -> Value {
    let Some(v) = e.vehicles.get_mut(id) else { return Value::Null };
    if let Some(l) = p.get("lights") {
        if let Ok(s) = serde_json::from_value::<LightState>(l.clone()) {
            v.extra.lights = s;
        }
    }
    let Some(t) = t else { return Value::Null };
    let def = v.def.clone();
    let mut r = v.extra.live.apply(&def, &mut v.sim, t);
    // the paint and the vars were used when building
    r.repaint = false;
    r.needs_rebuild.clear();
    json!(r)
}

/// The physics settings for this vehicle this frame (its own ABS, TCS and gearbox mode), and its tuning's
/// extra forces.
pub fn pre_step(v: &mut Vehicle, cfg: &PhysicsCfg) -> PhysicsCfg {
    let x = &mut v.extra;
    let t = &x.live.tuning;
    let mut c = cfg.clone();
    if let Some(b) = t.brakes.as_ref().and_then(|b| b.abs) {
        c.abs = b;
    }
    if let Some(b) = t.engine.as_ref().and_then(|e| e.tcs) {
        c.tcs = b;
    }
    if let Some(m) = t.gearbox.as_ref().and_then(|g| g.mode.as_deref()) {
        c.auto_gearbox = m == "auto";
    }
    if t.aero.is_some() || t.water.is_some() || t.aircraft.is_some() || !v.sim.extra_force.is_empty() {
        let eff = x.live.effective();
        x.profile = profiles::apply(&mut v.sim, &x.live.tuning, &eff, &x.flight);
    }
    c
}

/// After the frame: lights follow the car, the dashboard reads it, the props turn.
pub fn post_step(v: &mut Vehicle, dt: f64, cfg: &PhysicsCfg) {
    let a = v.sim.drivetrain.applied;
    v.extra.lights.update(dt, a.brake, a.gear, v.sim.steer_now);
    let redline = v.extra.live.tuning.engine.as_ref().and_then(|e| e.redline_rpm).unwrap_or(v.sim.drivetrain.max_rpm);
    v.extra.gauges = dash::gauges(&v.sim, &v.extra.lights, redline, cfg.abs);
    dash::animate(&mut v.vis, &v.def, &v.extra.gauges);
}

/// The lamp mask for the vehicle's draw (entity params.w).
pub fn lamp_mask(v: &Vehicle) -> f32 {
    v.extra.lights.mask() as f32
}

/// `vehicle_control` fields for lights and flight. Returns whether any was given.
pub fn control(v: &mut Vehicle, p: &Value) -> Result<bool, String> {
    let mut any = v.extra.lights.control(p)?;
    for (k, f) in [("pitch", &mut v.extra.flight.pitch), ("roll", &mut v.extra.flight.roll), ("yaw", &mut v.extra.flight.yaw)] {
        if let Some(x) = p.get(k).and_then(Value::as_f64) {
            *f = x.clamp(-1.0, 1.0);
            any = true;
        }
    }
    Ok(any)
}

/// Extra fields for `vehicle_state`.
pub fn extend_state(v: &Vehicle, out: &mut Value) {
    out["dashboard"] = json!(v.extra.gauges);
    out["lights"] = v.extra.lights.to_json();
    out["animated_props"] = dash::rigs(&v.vis);
    if !v.extra.live.tuning.to_json().as_object().is_some_and(|o| o.is_empty()) {
        out["tuned"] = json!(v.extra.live.tuning.to_json().as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default());
    }
    if v.extra.live.tuning.water.is_some() || v.extra.live.tuning.aircraft.is_some() || v.extra.live.tuning.aero.is_some() {
        out["forces"] = json!(v.extra.profile);
        out["flight_controls"] = json!(v.extra.flight);
    }
}

/// What a scene keeps of a vehicle's editor state.
pub fn save_vehicle(v: &Vehicle, out: &mut Value) {
    let t = v.extra.live.tuning.to_json();
    if !t.as_object().is_some_and(|o| o.is_empty()) {
        out["tuning"] = t;
    }
    out["lights"] = json!(v.extra.lights);
}

/// The car frame (right, up, back columns) and origin in the site frame.
pub fn car_frame(s: &Sim) -> (DMat3, DVec3) {
    let (fwd, up, left) = s.axes();
    (DMat3::from_cols(-left, up, -fwd), s.x[s.refn[0]])
}

/// Traffic cars further than this from the camera cast no real light (their lamps still glow).
pub const TRAFFIC_LIGHT_RANGE: f64 = 150.0;

/// Local lights for the vehicles on the body in view (engine.rs, with the entities' lights).
pub fn lights(e: &Engine, b2r: DMat3, center: DVec3, out: &mut Vec<crate::renderer::LightGpu>) {
    let fb = e.frame_body;
    let site = e.sites[fb];
    let sun = e.scripts.ctx.borrow().phys.sun_elevation as f32;
    for v in e.vehicles.list.iter().filter(|v| v.body == fb) {
        let mask = v.extra.lights.mask();
        if mask == 0 {
            continue;
        }
        let (f, _) = car_frame(&v.sim);
        let wp = site.to_body(v.sim.com);
        let rel0 = b2r * wp + center;
        if rel0.length() > 1500.0 {
            continue;
        }
        // traffic cars light the road only near the camera; further away their lamp glow is enough
        if v.name.starts_with("traffic:") && rel0.length() > TRAFFIC_LIGHT_RANGE {
            continue;
        }
        let (ex, eu, ez) = site.axes_at(wp);
        let axes = b2r * DMat3::from_cols(ex, eu, ez) * f;
        for l in lights::lit(&v.extra.lamps, mask) {
            let Some(&np) = v.sim.x.get(l.node) else { continue };
            let off = DVec3::new(-l.offset.x, l.offset.z, l.offset.y);
            let pos = np + f * off;
            let rel = b2r * site.to_body(pos) + center;
            // (a beam with an edge is aimed as the law wants it, whatever the mod's cone did)
            let pitch = if lights::beam(l.function).is_some_and(|b| b != 3.0) { -0.06 } else { l.dir.z };
            let dir = DVec3::new(-l.dir.x, pitch, l.dir.y);
            let c = l.color;
            let el = crate::lights::EntityLight {
                color: format!("#{:02x}{:02x}{:02x}", (c[0].clamp(0.0, 1.0) * 255.0) as u8, (c[1].clamp(0.0, 1.0) * 255.0) as u8, (c[2].clamp(0.0, 1.0) * 255.0) as u8),
                // (a tail lamp or an indicator does not colour a road that lies in daylight)
                brightness: l.brightness * lights::by_day(sun).powi(if lights::beam(l.function).is_some() { 1 } else { 2 }),
                range: l.range,
                spot: l.spot,
                direction: dir.as_vec3().to_array(),
                offset: [0.0; 3],
                flicker: 0.0,
                on: true,
                dusk: false,
                // (inside the lamp's own glass and housing: a shadow would black it out)
                shadows: false,
                size: 0.1,
                room: None,
            };
            let mut g = crate::lights::gpu(&el, rel, axes, e.time, v.id * 64 + l.function);
            if let (true, Some(beam)) = (l.spot > 0.0, lights::beam(l.function)) {
                (g.dir_inner[3], g.color[3]) = (beam, 0.2);
            }
            out.push(g);
        }
    }
}

// ------------------------------------------------------------------ tools

fn id_of(e: &Engine, p: &Value) -> Result<u32, String> {
    if let Some(i) = p.get("id").and_then(Value::as_u64) {
        return Ok(i as u32);
    }
    if let Some(d) = e.vehicles.driving {
        return Ok(d);
    }
    match e.vehicles.list.len() {
        0 => Err("no vehicles: spawn one with vehicle_spawn".into()),
        1 => Ok(e.vehicles.list[0].id),
        _ => Err(format!("several vehicles: pass id ({})", e.vehicles.list.iter().map(|v| v.id.to_string()).collect::<Vec<_>>().join(", "))),
    }
}

const SECTIONS: &[&str] = &["engine", "gearbox", "suspension", "tyres", "brakes", "aero", "ballast", "damage", "paint", "sound", "water", "aircraft", "vars", "description"];

/// Draw the vehicle again with its tuning's paint.
fn repaint(e: &mut Engine, id: u32) -> Result<f64, String> {
    let t0 = std::time::Instant::now();
    let Some(v) = e.vehicles.get(id) else { return Err(format!("no vehicle {id}")) };
    let (cols, slots) = v.extra.live.paints(&v.def.paints);
    let (paints, finish) = finish_of(&slots);
    let paints = if paints.is_empty() { cols } else { paints };
    if v.fit.is_some() {
        // (a built-in car's paint is a colour per instance)
        e.vehicles.get_mut(id).ok_or("vehicle gone")?.paints = paints;
        return Ok(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let vis = flex::build_with(&e.vehicles.vfs, &v.def, &paints, &finish);
    let name = v.mesh_name.clone();
    let gone: std::collections::HashSet<String> = [name.clone()].into_iter().collect();
    let moved = e.renderer.remove_entity_meshes(&gone);
    e.anims.remap(&moved);
    super::world::remap(&mut e.vehicles, &moved);
    let range = e.renderer.add_entity_mesh(&name, &vis.mesh);
    let v = e.vehicles.get_mut(id).ok_or("vehicle gone")?;
    v.extra.meshes = mesh_centres(&vis);
    v.vis = vis;
    v.range = Some(range);
    v.paints = paints;
    Ok(t0.elapsed().as_secs_f64() * 1000.0)
}

/// Assemble the vehicle again (its jbeam variables changed) and put it where it is, keeping id and tuning.
fn rebuild(e: &mut Engine, id: u32) -> Result<(), String> {
    let (model, config, vars, tuning, at, yaw) = {
        let v = e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?;
        let (fwd, _, _) = v.sim.axes();
        (v.model.clone(), v.config.clone(), v.extra.live.tuning.vars.clone().unwrap_or_default(), v.extra.live.tuning.clone(), v.sim.com, fwd.x.atan2(-fwd.z))
    };
    let def = e.vehicles.def_with(&model, &config, &vars)?;
    let cfg = e.vehicles.cfg.clone();
    let fb = e.vehicles.get(id).map(|v| v.body).unwrap_or(e.frame_body);
    let mut sim = Sim::new(&def, DVec3::new(at.x, 0.0, at.z), yaw, &cfg);
    let gap = sim.x.iter().map(|q| q.y - e.ground_on(fb, q.x, q.z) as f64).fold(f64::MAX, f64::min);
    sim.translate(DVec3::new(0.0, 0.05 - gap, 0.0));
    let v = e.vehicles.get_mut(id).ok_or("vehicle gone")?;
    let lights = v.extra.lights.clone();
    v.extra = Box::new(Extra::new(&def, &sim, &v.vis));
    v.extra.lights = lights;
    v.def = def.clone();
    v.sim = sim;
    let mut t = tuning;
    t.vars = Some(vars);
    let v = e.vehicles.get_mut(id).ok_or("vehicle gone")?;
    let _ = v.extra.live.apply(&def, &mut v.sim, t);
    repaint(e, id)?;
    Ok(())
}

fn t_tune(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let mut patch = serde_json::Map::new();
    for k in SECTIONS {
        if let Some(x) = p.get(*k) {
            patch.insert(k.to_string(), x.clone());
        }
    }
    let replace = p.get("replace").and_then(Value::as_bool).unwrap_or(false);
    let v = e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let base = if let Some(name) = p.get("load").and_then(Value::as_str) {
        load_file(&tunings_dir(), name)?
    } else if replace {
        Tuning::default()
    } else {
        v.extra.live.tuning.clone()
    };
    let next = base.overlay(&Value::Object(patch))?;
    next.check()?;
    let def = v.def.clone();
    let r = v.extra.live.apply(&def, &mut v.sim, next);
    let mut out = json!({"id": id, "applied": r.applied, "warnings": r.warnings});
    if r.repaint {
        out["repaint_ms"] = json!(repaint(e, id)?.round());
    }
    if !r.needs_rebuild.is_empty() {
        if p.get("rebuild").and_then(Value::as_bool).unwrap_or(true) {
            rebuild(e, id)?;
            out["rebuilt"] = json!(r.needs_rebuild);
        } else {
            out["needs_rebuild"] = json!(r.needs_rebuild);
        }
    }
    let v = e.vehicles.get(id).ok_or("vehicle gone")?;
    out["tuning"] = v.extra.live.tuning.to_json();
    out["derived"] = tuning::derived(&v.def, &v.extra.live.effective(), &v.sim.m);
    Ok(out)
}

fn t_tuning(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let v = e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let l = &v.extra.live;
    let eff = l.effective();
    let lay = &l.layout;
    Ok(json!({
        "id": id, "model": v.model, "config": v.config,
        "tuning": l.tuning.to_json(),
        "fields_needing_rebuild": l.tuning.needs_rebuild(),
        "effective": eff.to_json(),
        "imported": l.imported.to_json(),
        "derived": tuning::derived(&v.def, &eff, &v.sim.m),
        "found": {
            "axles": lay.axles.iter().map(|a| json!({"y": (a.0 * 100.0).round() / 100.0, "wheels": a.1.iter().map(|w| v.def.wheels[*w].name.clone()).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "springs": lay.springs.len(), "dampers": lay.dampers.len(), "anti_roll_bars": lay.arb_torsion.len() + lay.arb_beams.len(), "suspension_found_by": lay.found_by,
            "tyre_nodes": lay.tyre_nodes.len(),
            "zone_beams": tuning::ZONES.iter().enumerate().map(|(i, z)| (z.to_string(), json!(lay.zone.iter().filter(|x| **x == Some(i as u8)).count()))).collect::<serde_json::Map<_, _>>(),
            "lamps": v.extra.lamps.iter().map(|l| json!({"function": lights::FUNCTION_NAMES[l.function as usize], "source": l.source})).collect::<Vec<_>>(),
            "animated_props": dash::rigs(&v.vis),
        },
        "variables": v.def.variables,
        "live": "every section applies to the running vehicle; vars assemble it again in place (rebuild); paint redraws it",
    }))
}

fn t_save(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(Value::as_str).ok_or("name is required")?;
    let t = match p.get("tuning") {
        Some(v) => Tuning::from_json(v)?,
        None => {
            let id = id_of(e, p)?;
            e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?.extra.live.tuning.clone()
        }
    };
    t.check()?;
    let mut t = t;
    if let Some(d) = p.get("description").and_then(Value::as_str) {
        t.description = d.into();
    }
    let path = save_file(&tunings_dir(), name, &t)?;
    Ok(json!({"name": name, "path": path.display().to_string(), "tuning": t.to_json()}))
}

fn t_list(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let dir = tunings_dir();
    Ok(json!({"dir": dir.display().to_string(), "tunings": list_files(&dir)}))
}

fn t_delete(_e: &mut Engine, p: &Value) -> Result<Value, String> {
    let name = p.get("name").and_then(Value::as_str).ok_or("name is required")?;
    let path = tuning_path(&tunings_dir(), name)?;
    std::fs::remove_file(&path).map_err(|_| format!("no tuning '{name}'"))?;
    Ok(json!({"deleted": name}))
}

fn t_options(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    Ok(json!({
        "sections": SECTIONS,
        "tyre_compounds": tuning::COMPOUNDS.iter().map(|c| json!({"name": c.0, "grip": c.1, "sliding_grip": c.2, "about": c.3})).collect::<Vec<_>>(),
        "paint_presets": tuning::PAINT_PRESETS.iter().map(|c| json!({"name": c.0, "color": c.1, "metallic": c.2, "roughness": c.3, "clearcoat": c.4})).collect::<Vec<_>>(),
        "damage_zones": tuning::ZONES,
        "light_functions": lights::FUNCTION_NAMES,
        "car_frame": "metres from the reference node: x right, y up, z back (the frame the drawn mesh uses)",
        "defaults": {"sound": tuning::SoundProfile::default(), "water": tuning::WaterProfile::default(), "aircraft": tuning::AircraftProfile::default()},
        "docs": "docs/VEHICLE_EDITOR.md",
    }))
}

fn t_lights(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let v = e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?;
    v.extra.lights.control(p)?;
    if let Some(b) = p.get("auto_cancel").and_then(Value::as_bool) {
        v.extra.lights.auto_cancel = b;
    }
    Ok(json!({"id": id, "lights": v.extra.lights.to_json(), "lamps": v.extra.lamps.iter().map(|l| json!({"function": lights::FUNCTION_NAMES[l.function as usize], "source": l.source, "brightness": l.brightness, "range": l.range, "spot_deg": l.spot})).collect::<Vec<_>>()}))
}

/// Seats and entry points in the car frame and the world (site) frame.
pub fn seats_json(v: &Vehicle) -> Value {
    let lay = seats::layout(&v.def, &v.extra.meshes);
    let refp = tuning::ref_pos(&v.def);
    let mut car = seats::car_frame(&lay, refp);
    let (f, o) = car_frame(&v.sim);
    let world = |c: &Value| -> Value {
        let a = c.as_array().map(|a| DVec3::new(a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)));
        match a {
            Some(p) => {
                let w = o + f * p;
                json!([(w.x * 1000.0).round() / 1000.0, (w.y * 1000.0).round() / 1000.0, (w.z * 1000.0).round() / 1000.0])
            }
            None => Value::Null,
        }
    };
    let mut wseats = vec![];
    for s in car["seats"].as_array().cloned().unwrap_or_default() {
        let mut w = json!({"index": s["index"], "role": s["role"]});
        for k in ["hip", "head", "left_foot", "right_foot", "steering_wheel", "stand", "approach"] {
            w[k] = world(&s[k]);
        }
        if let Some(pd) = s.get("pedals").filter(|x| !x.is_null()) {
            w["pedals"] = json!({"clutch": world(&pd["clutch"]), "brake": world(&pd["brake"]), "throttle": world(&pd["throttle"])});
        }
        wseats.push(w);
    }
    let wdoors: Vec<Value> = car["doors"].as_array().cloned().unwrap_or_default().iter().map(|d| json!({"index": d["index"], "hinge": world(&d["hinge"]), "handle": world(&d["handle"]), "rear_edge": world(&d["rear_edge"])})).collect();
    let (fwd, up, _) = v.sim.axes();
    car["world"] = json!({
        "frame": "site frame of the vehicle's body (as vehicle_state position)",
        "forward": fwd.to_array().map(|x| (x * 1000.0).round() / 1000.0), "up": up.to_array().map(|x| (x * 1000.0).round() / 1000.0),
        "heading": fwd.x.atan2(-fwd.z).to_degrees().rem_euclid(360.0).round(),
        "seats": wseats, "doors": wdoors,
    });
    car["car_frame"] = json!({
        "about": "metres from the reference node: x right, y up, z back (forward is -z); the frame the drawn mesh uses",
        "origin_world": o.to_array().map(|x| (x * 1000.0).round() / 1000.0),
        "axes_world": {"x": f.x_axis.to_array().map(|x| (x * 1000.0).round() / 1000.0), "y": f.y_axis.to_array().map(|x| (x * 1000.0).round() / 1000.0), "z": f.z_axis.to_array().map(|x| (x * 1000.0).round() / 1000.0)},
    });
    car
}

fn t_seats(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let v = e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let mut out = seats_json(v);
    out["id"] = json!(id);
    Ok(out)
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, obj, string, Tool};
    vec![
        Tool::new("vehicle_tune", "vehicles", "Tune a spawned vehicle while it runs: engine (torque curve or scale, idle, redline, rev limiter, inertia, tcs), gearbox (ratios, reverse, final drive, shift points, auto/manual), suspension per axle (spring rate, bump and rebound damping, ride height, anti-roll), tyres (compound, grip, pressures), brakes (torque, front bias, parking, ABS), aero (Cd, frontal area, downforce front/rear), ballast, damage zones, paint, engine sound curves, boat and aircraft profiles, and jbeam vars. Fields merge into the vehicle's current tuning (null clears one); everything applies live except vars, which assemble the vehicle again in place, and paint, which redraws it. See docs/VEHICLE_EDITOR.md.")
            .param(int("id", "Vehicle id (default: the one driven, or the only one)."))
            .param(obj("engine", "{torque_curve: [[rpm, Nm]...], torque_scale, boost_psi, idle_rpm, redline_rpm, rev_limiter_rpm, inertia, tcs}"))
            .param(obj("gearbox", "{ratios: [first, second...], reverse, final_drive, shift_up_rpm, shift_down_rpm, mode: auto|manual}"))
            .param(obj("suspension", "{front: {spring_rate N/m, bump_damping, rebound_damping N s/m, ride_height m (+up), anti_roll}, rear: {...}}"))
            .param(obj("tyres", "{compound: stock|street|sport|slick|offroad|snow, grip (multiplier), pressure_front_psi, pressure_rear_psi}"))
            .param(obj("brakes", "{torque_nm (all wheels together), bias_front 0..1, parking_torque_nm, abs}"))
            .param(obj("aero", "{drag_coefficient, frontal_area m2, downforce_front, downforce_rear (N at 100 km/h), body_aero_scale}"))
            .param(arr("ballast", "[{mass_kg, position: [x, y, z] car frame (x right, y up, z back), name}]"))
            .param(obj("damage", "{zones: {front|rear|left|right|roof|underbody: {deform, strength}}} multipliers"))
            .param(obj("paint", "{preset (tuning_options lists them), slots: [{color '#rrggbb', metallic, roughness, clearcoat}]}"))
            .param(obj("sound", "Engine sound curves: {cylinders, volume, pitch, layers: [{name, order, gain: [[rpm, gain]], load, roughness}], exhaust, crackle, intake}"))
            .param(obj("water", "Boat profile: {buoyancy, hull_drag, lateral_drag, propeller_thrust, rudder}; null removes it"))
            .param(obj("aircraft", "Aircraft profile: {wing_area, lift_slope, cl0, cl_max, cd0, induced, thrust, pitch_authority, roll_authority, yaw_authority}; null removes it"))
            .param(obj("vars", "jbeam variables, e.g. {\"$spring_F\": 90000}: the vehicle is assembled again in place"))
            .param(string("description", "A note kept with the tuning."))
            .param(string("load", "Start from this saved tuning (tunings/<name>.json) instead of the current one."))
            .param(boolean("replace", "Start from nothing (the mod's values) instead of the current tuning."))
            .param(boolean("rebuild", "Assemble again now when vars changed (default true)."))
            .returns("{id, applied, warnings, rebuilt?, needs_rebuild?, repaint_ms?, tuning, derived}")
            .run(t_tune),
        Tool::new("vehicle_tuning", "vehicles", "A vehicle's tuning: the overlay it has, the effective values, the mod's imported values alongside, derived numbers (power and torque peaks, top speed per gear, 0-100 km/h estimate, mass, weight distribution, centre of mass), what was found (axles, springs, dampers, anti-roll bars, damage-zone beams, lamps, animated props) and the jbeam variables with their ranges.")
            .param(int("id", "Vehicle id."))
            .returns("{tuning, effective, imported, derived, found, variables}")
            .run(t_tuning),
        Tool::new("save_tuning", "vehicles", "Save a vehicle's tuning (or a given tuning object) as tunings/<name>.json, to load onto any vehicle with vehicle_tune {load} or vehicle_spawn {tuning: name}.")
            .param(string("name", "1-64 letters, digits, '-' or '_'.").req())
            .param(int("id", "Vehicle whose tuning to save (default: the one driven, or the only one)."))
            .param(obj("tuning", "A tuning object to save instead."))
            .param(string("description", "A note kept with it."))
            .returns("{name, path, tuning}")
            .run(t_save),
        Tool::new("list_tunings", "vehicles", "The saved tunings in the tunings folder, with the sections each sets.")
            .returns("{dir, tunings: [{name, description, sections}]}")
            .run(t_list),
        Tool::new("delete_tuning", "vehicles", "Delete a saved tuning.")
            .param(string("name", "Tuning name.").req())
            .run(t_delete),
        Tool::new("tuning_options", "vehicles", "What a tuning can hold: sections, tyre compounds, paint presets, damage zones, light functions, the car frame, and the default sound, boat and aircraft profiles.")
            .run(t_options),
        Tool::new("vehicle_lights", "vehicles", "Switch a vehicle's lights: headlights (off, parking, low, high), high beam, indicators (left, right, off; they blink and cancel themselves after the turn), hazards, fog lights. Brake and reverse lights follow the car. Lit lamps glow and cast real light. The same fields work in vehicle_control.")
            .param(int("id", "Vehicle id."))
            .param(crate::tools::any("headlights", "off, parking, low, high, or true/false."))
            .param(boolean("high_beam", "High beam on or off."))
            .param(crate::tools::any("indicator", "left, right or off (or -1, 0, 1)."))
            .param(boolean("hazards", "Hazard lights."))
            .param(boolean("fog_lights", "Fog lights."))
            .param(boolean("auto_cancel", "Indicators switch off when the steering comes back (default true)."))
            .returns("{id, lights, lamps}")
            .run(t_lights),
        Tool::new("vehicle_seats", "vehicles", "Seats and the ways in, for animating characters getting in and out: per seat the hip point, head, feet, pedals and steering wheel (driver), its door (hinge, handle, back edge, swing), where to stand outside and an approach point clear of the door, in the car frame (x right, y up, z back from the reference node) and the world (site) frame. Found from the mod's seat and door node groups and props, with fallbacks from the body's size; notes say which.")
            .param(int("id", "Vehicle id."))
            .returns("{driver_side, ground_y, seats, doors, notes, world: {forward, up, heading, seats, doors}, car_frame}")
            .run(t_seats),
    ]
}

/// Console: `carlights`, `carleft`, `carright`, `carhazards`, `tune <name>`.
pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    let id = id_of(e, &json!({}))?;
    let v = e.vehicles.get_mut(id).ok_or("no vehicle")?;
    let l = &mut v.extra.lights;
    match cmd {
        "carlights" => {
            l.headlights = match l.headlights {
                lights::Headlights::Off => lights::Headlights::Low,
                lights::Headlights::Parking => lights::Headlights::Low,
                lights::Headlights::Low => lights::Headlights::High,
                lights::Headlights::High => lights::Headlights::Off,
            };
            Ok(format!("headlights {:?}", l.headlights).to_lowercase())
        }
        "carleft" | "carright" => {
            let d = if cmd == "carleft" { -1 } else { 1 };
            let now = if l.indicator == d { 0 } else { d };
            l.set_indicator(now);
            Ok(format!("indicator {}", match now { -1 => "left", 1 => "right", _ => "off" }))
        }
        "carhazards" => {
            l.hazards = !l.hazards;
            Ok(format!("hazards {}", if l.hazards { "on" } else { "off" }))
        }
        "tune" => {
            let name = args.first().ok_or("tune <saved tuning name>")?;
            let r = t_tune(e, &json!({"id": id, "load": name}))?;
            Ok(format!("tuning '{name}' applied: {}", r["applied"]))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunings_save_and_load_by_name() {
        let dir = std::env::temp_dir().join(format!("autbot_tunings_{}", std::process::id()));
        let t = Tuning::from_json(&json!({"engine": {"torque_scale": 1.25}, "tyres": {"compound": "sport"}})).unwrap();
        let p = save_file(&dir, "street_pack", &t).unwrap();
        assert!(p.exists());
        let back = load_file(&dir, "street_pack").unwrap();
        assert_eq!(back.engine, t.engine);
        assert_eq!(back.name, "street_pack");
        assert_eq!(list_files(&dir)[0]["name"], "street_pack");
        assert!(save_file(&dir, "../evil", &t).is_err());
        assert!(load_file(&dir, "missing").is_err());
        let _ = std::fs::remove_dir_all(&dir);
        // spawn paints from a preset
        let t = Tuning::from_json(&json!({"paint": {"preset": "matte black"}})).unwrap();
        let (cols, fin) = spawn_paints(Some(&t), vec![[0.5, 0.5, 0.5, 1.0]]);
        assert_eq!(cols.len(), 1);
        assert!(fin[0].roughness > 0.8);
    }
}
