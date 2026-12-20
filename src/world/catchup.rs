//! Catch-up simulation: what happened in a district while nobody was there.
//!
//! The honest, simple form of background simulation: nothing far away is simulated frame by frame. Instead, when
//! a cell comes back (`world::on_cell_load`), every registered hook is handed its entities and the simulated days
//! since it was last live, and brings them up to now in one go. Lifecycles (lifecycle.rs) are the built-in hook:
//! their state is a pure function of time, so catching up gives exactly what watching would have. Other systems
//! (NPC populations, traffic, anything a game adds) register their own with `register`.
//!
//! Live entities are not waiting for a load: `tick_live` brings their lifecycles up to date a few times a second,
//! raising `lifecycle_changed` for each transition. And `get_entity` on an unloaded entity reports the state it
//! is in now, computed on read without changing the store (`read_view`).
//!
//! Tree regrowth (destruction.rs) does not need a hook: its records are global (not per cell) and each is a time
//! stamp compared with the clock on every sweep, so a tree regrows on time whether its cell is live or not.

use super::cells::CellKey;
use super::lifecycle::{self, Library, Lifecycle, Look};
use crate::engine::Engine;
use crate::scene::Entity;
use serde_json::{json, Value};
use std::collections::HashSet;

/// What a catch-up hook is given: the cell coming back, the simulated days since it was last live (None the
/// first time in this world), the clock now (days) and the cell's entities, which it may change, add to or remove
/// from before they join the live list.
pub struct CellLoad<'a> {
    pub cell: CellKey,
    pub elapsed_days: Option<f64>,
    pub now_days: f64,
    pub entities: &'a mut Vec<Entity>,
}

/// A catch-up hook. It gets the engine too (to read settings, raise events, look things up).
pub type CatchUpFn = Box<dyn FnMut(&mut Engine, &mut CellLoad)>;

/// The hooks every world starts with.
pub fn builtin_hooks() -> Vec<(String, CatchUpFn)> {
    vec![("lifecycle".to_string(), Box::new(lifecycle_hook))]
}

/// Add a catch-up hook (a system's own catch-up: NPC populations, traffic...). One of the same name is replaced.
#[allow(dead_code)] // the entry point for other systems; lifecycles are built in
pub fn register(e: &mut Engine, name: &str, f: CatchUpFn) {
    e.world.catch_up.retain(|(n, _)| n != name);
    e.world.catch_up.push((name.to_string(), f));
}

/// Run every hook on a cell coming back.
pub fn run_hooks(e: &mut Engine, cell: CellKey, elapsed_days: Option<f64>, ents: &mut Vec<Entity>) {
    let mut hooks = std::mem::take(&mut e.world.catch_up);
    let mut load = CellLoad { cell, elapsed_days, now_days: super::now(e).days(), entities: ents };
    for (_, h) in hooks.iter_mut() {
        h(e, &mut load);
    }
    // (a hook may have registered another meanwhile)
    hooks.append(&mut e.world.catch_up);
    e.world.catch_up = hooks;
}

fn lifecycle_hook(e: &mut Engine, load: &mut CellLoad) {
    let r = lifecycle::catch_up(load.entities, load.now_days, Library::get());
    if r.changed == 0 {
        return;
    }
    let t = e.time;
    let list: Vec<Value> = r.transitions.iter().take(50).map(|(id, f, to, at)| json!({"id": id, "from": f, "to": to, "at_day": at})).collect();
    e.agent.emit(t, "cell_caught_up", json!({"cell": load.cell.to_string(), "elapsed_days": load.elapsed_days, "changed": r.changed, "removed": r.removed, "transitions": list, "transitions_total": r.transitions.len()}));
}

/// Bring the lifecycles of live entities up to date: a few times a second, and at once when the clock jumps.
pub fn tick_live(e: &mut Engine, dt: f32) {
    let now = super::now(e).days();
    let w = &mut e.world;
    w.lc_timer += dt as f64;
    let jumped = !(now - w.lc_last).abs().is_finite() || (now - w.lc_last).abs() > 0.01;
    if now == w.lc_last || (w.lc_timer < 0.25 && !jumped) {
        return;
    }
    w.lc_timer = 0.0;
    w.lc_last = now;
    let lib = Library::get();
    let mut changes: Vec<(u32, String, String, f64)> = vec![];
    let mut removed: HashSet<u32> = HashSet::new();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for ent in c.entities.iter_mut().filter(|x| x.lifecycle.is_some()) {
            let (steps, gone) = lifecycle::update(ent, now, lib);
            for s in steps {
                changes.push((ent.id, s.from, s.to, s.at));
            }
            if gone {
                removed.insert(ent.id);
            }
        }
        if !removed.is_empty() {
            c.entities.retain(|x| !removed.contains(&x.id));
        }
    }
    let t = e.time;
    for (id, from, to, at) in changes {
        e.agent.emit(t, "lifecycle_changed", json!({"id": id, "from": from, "to": to, "at_day": at, "removed": removed.contains(&id)}));
    }
    for id in removed {
        e.agent.emit(t, "entity_deleted", json!({"id": id, "by": "lifecycle"}));
    }
}

/// `get_entity`: an entity's lifecycle brought up to now on a copy (an unloaded one is not touched in the store).
/// Returns what that changed, for the reply.
pub fn read_view(e: &Engine, ent: &mut Entity) -> Option<Value> {
    ent.lifecycle.as_ref()?;
    let (steps, removed) = lifecycle::update(ent, super::now(e).days(), Library::get());
    if steps.is_empty() {
        return None;
    }
    Some(json!({"transitions_since_last_seen": steps.iter().map(|s| json!({"from": s.from, "to": s.to, "at_day": s.at})).collect::<Vec<_>>(), "removed": removed,
                "note": "caught up on read: the entity's cell is brought up to date like this when it loads"}))
}

/// The ids a lifecycle tool works on: `id`, `ids` and/or `filter` (query_entities keys; stored entities included).
fn targets(e: &Engine, p: &Value) -> Result<Vec<u32>, String> {
    let mut ids: Vec<u32> = vec![];
    if let Some(id) = p.get("id").and_then(Value::as_u64) {
        ids.push(id as u32);
    }
    if let Some(a) = p.get("ids").and_then(Value::as_array) {
        for x in a {
            ids.push(x.as_u64().ok_or("ids must be entity ids")? as u32);
        }
    }
    if let Some(f) = p.get("filter").filter(|f| !f.is_null()) {
        ids.extend(crate::agent::filter_ids(e, f, true)?);
    }
    if ids.is_empty() && p.get("filter").is_none() {
        return Err("pass id, ids or filter".into());
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Change entities by id wherever they are (live, or stored a cell at a time). `f` returns true when it changed
/// one; entities it asks to remove (second value) are deleted. Returns the ids changed and the ids not found.
fn edit(e: &mut Engine, ids: &[u32], mut f: impl FnMut(&mut Entity) -> Result<(bool, bool), String>) -> Result<(Vec<u32>, Vec<u32>), String> {
    let want: HashSet<u32> = ids.iter().copied().collect();
    let mut changed = vec![];
    let mut gone: HashSet<u32> = HashSet::new();
    let mut seen: HashSet<u32> = HashSet::new();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for ent in c.entities.iter_mut().filter(|x| want.contains(&x.id)) {
            seen.insert(ent.id);
            let (ch, rm) = f(ent)?;
            if ch {
                changed.push(ent.id);
            }
            if rm {
                gone.insert(ent.id);
            }
        }
    }
    let stored: HashSet<u32> = want.iter().copied().filter(|id| !seen.contains(id) && e.world.store.contains(*id)).collect();
    let mut stored_gone = HashSet::new();
    let ch = super::edit_stored(e, &stored, |ent| {
        let (ch, rm) = f(ent)?;
        if rm {
            stored_gone.insert(ent.id);
        }
        Ok(ch)
    })?;
    seen.extend(stored.iter().copied());
    changed.extend(ch);
    if !gone.is_empty() {
        e.scripts.ctx.borrow_mut().entities.retain(|x| !gone.contains(&x.id));
    }
    if !stored_gone.is_empty() {
        super::remove_ids(e, &stored_gone);
    }
    let mut missing: Vec<u32> = want.into_iter().filter(|id| !seen.contains(id)).collect();
    missing.sort_unstable();
    changed.sort_unstable();
    Ok((changed, missing))
}

fn set_lifecycle(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let lib = Library::get();
    let ids = targets(e, p)?;
    let now = super::now(e).days();
    let clear = p["clear"].as_bool().unwrap_or(false);
    let mut template = Lifecycle {
        preset: p["preset"].as_str().unwrap_or_default().to_string(),
        rules: match p.get("rules") {
            Some(r) if !r.is_null() => serde_json::from_value(r.clone()).map_err(|x| format!("rules: {x}"))?,
            _ => vec![],
        },
        states: match p.get("states") {
            Some(s) if !s.is_null() => serde_json::from_value(s.clone()).map_err(|x| format!("states: {x}"))?,
            _ => Default::default(),
        },
        seed: p["seed"].as_u64().unwrap_or(0),
        ..Default::default()
    };
    let since = p.get("since").and_then(Value::as_f64).unwrap_or(now);
    template.since = since;
    if !clear {
        lifecycle::validate(&template, lib)?;
        for m in lifecycle::meshes(&template, lib) {
            e.check_mesh(&m)?;
        }
    }
    let state = match p["state"].as_str() {
        Some(s) => s.to_string(),
        None => lib.presets.get(&template.preset).map(|x| x.initial.clone()).filter(|s| !s.is_empty()).or_else(|| template.rules.first().map(|r| r.from.clone())).unwrap_or_default(),
    };
    if !clear && state.is_empty() {
        return Err("set_lifecycle: no state to start in (pass state)".into());
    }
    let mut states = vec![];
    let (changed, missing) = edit(e, &ids, |ent| {
        if clear {
            let had = ent.lifecycle.take();
            if let Some(o) = had.and_then(|l| l.original) {
                ent.color = o.color;
                ent.emissive = o.emissive;
                ent.mesh = o.mesh;
                ent.scale = o.scale;
            }
            return Ok((true, false));
        }
        let mut lc = template.clone();
        // the look to restore is the one from before any lifecycle
        lc.original = Some(ent.lifecycle.as_ref().and_then(|l| l.original.clone()).unwrap_or_else(|| Look::of(ent)));
        ent.lifecycle = Some(Box::new(lc));
        let rm = lifecycle::enter(ent, &state, since, lib);
        // a start in the past: what has happened since happens now
        let (_, rm2) = lifecycle::update(ent, now, lib);
        states.push(json!({"id": ent.id, "state": ent.lifecycle.as_ref().map(|l| l.state.clone()), "since": ent.lifecycle.as_ref().map(|l| l.since), "next_due_day": ent.lifecycle.as_ref().and_then(|l| lifecycle::due(l, ent.id, lib))}));
        Ok((true, rm || rm2))
    })?;
    if changed.is_empty() && !missing.is_empty() {
        return Err(format!("no entity {}", missing.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ")));
    }
    Ok(json!({"count": changed.len(), "updated": changed, "missing": missing, "entities": states.into_iter().take(100).collect::<Vec<_>>(), "now_day": now}))
}

fn damage_entity(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let lib = Library::get();
    let cause = p["cause"].as_str().unwrap_or("script").to_string();
    let cfg = &e.destroy.cfg;
    if !cfg.causes.iter().any(|c| *c == cause) {
        return Err(format!(
            "the destruction profile '{}' does not let '{cause}' break things (causes: {}). set_destruction {{profile: \"light\"}} or add the cause.",
            cfg.profile,
            if cfg.causes.is_empty() { "none".to_string() } else { cfg.causes.join(", ") }
        ));
    }
    let ids = targets(e, p)?;
    let now = super::now(e).days();
    let preset = p["preset"].as_str().map(String::from);
    if let Some(pr) = &preset
        && !lib.presets.contains_key(pr) {
            return Err(format!("no lifecycle preset '{pr}' (presets: {})", lib.presets.keys().cloned().collect::<Vec<_>>().join(", ")));
        }
    let state = p["state"].as_str().map(String::from);
    let mut done = vec![];
    let mut skipped = vec![];
    let (_, missing) = edit(e, &ids, |ent| {
        if ent.lifecycle.is_none() {
            match &preset {
                Some(pr) => ent.lifecycle = Some(Box::new(Lifecycle { preset: pr.clone(), state: lib.presets[pr].initial.clone(), since: now, original: Some(Look::of(ent)), ..Default::default() })),
                None => {
                    skipped.push(ent.id);
                    return Ok((false, false));
                }
            }
        }
        let lc = ent.lifecycle.as_ref().unwrap();
        let to = state.clone().or_else(|| lib.presets.get(&lc.preset).map(|x| x.damaged.clone()).filter(|s| !s.is_empty())).unwrap_or_else(|| "damaged".into());
        let from = lc.state.clone();
        let rm = lifecycle::enter(ent, &to, now, lib);
        done.push((ent.id, from, to));
        Ok((true, rm))
    })?;
    let t = e.time;
    for (id, from, to) in &done {
        e.agent.emit(t, "lifecycle_changed", json!({"id": id, "from": from, "to": to, "at_day": now, "cause": cause}));
    }
    if done.is_empty() && !missing.is_empty() {
        return Err(format!("no entity {}", missing.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ")));
    }
    Ok(json!({
        "damaged": done.iter().map(|(id, f, to)| json!({"id": id, "from": f, "to": to})).collect::<Vec<_>>(),
        "no_lifecycle": skipped, "missing": missing, "cause": cause, "now_day": now,
        "note": if skipped.is_empty() { Value::Null } else { json!("entities without a lifecycle are left alone: pass preset (e.g. storefront), or set_lifecycle first") },
    }))
}

fn skip_time(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let days = p["days"].as_f64().unwrap_or(0.0) + p["hours"].as_f64().unwrap_or(0.0) / 24.0;
    if days <= 0.0 || days > 3650.0 {
        return Err("skip_time: pass days and/or hours adding up to more than 0 and at most ten years".into());
    }
    let before = super::now(e).days();
    e.skip_days(days);
    // live lifecycles at once (stored cells catch up as they load)
    tick_live(e, 0.0);
    let t = e.time;
    e.agent.emit(t, "time_skipped", json!({"days": days, "from_day": before}));
    Ok(json!({"skipped_days": days, "day": e.day, "time_of_day": e.settings.time_of_day, "now_day": super::now(e).days(),
              "note": "live lifecycles have caught up; unloaded cells catch up when they load (get_entity shows an unloaded entity's state now)"}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
    vec![
        Tool::new("set_lifecycle", "world streaming", "Give entities a lifecycle: a state that changes by rule over game days (damaged -> boarded -> repairing -> intact, a wreck towed, litter swept up, a crop growing). Use a preset (lifecycle_presets) or your own rules. Transitions follow from the clock, so a district you leave and come back to days later is in the state the rules say (caught up as its cell loads). Works on unloaded entities too.")
            .param(int("id", "Entity id.").min(0.0))
            .param(arr("ids", "Entity ids."))
            .param(obj("filter", "Entities matching a query_entities filter ({tag, name, mesh, near, radius...}); unloaded ones too."))
            .param(string("preset", "A preset from lifecycle_presets: storefront, house, vehicle_wreck, litter, debris, crop, or one a game adds in rules/lifecycle.json."))
            .param(any("rules", "Rules of your own instead of the preset's: [{from, to, after_days, chance?, set?: {color, emissive, mesh, scale, scale_factor, tags_add, tags_remove, data, restore, remove}}]."))
            .param(obj("states", "What entering a state changes, by state: {damaged: {color: [0.2,0.2,0.2], tags_add: [\"damaged\"]}}. Added to the preset's."))
            .param(string("state", "State to start in (default: the preset's initial state, or the first rule's from)."))
            .param(num("since", "When it entered that state, in simulated days (day + time_of_day/24; default now). A time in the past applies what has happened since.").big())
            .param(int("seed", "Mixed into the chance rolls (default 0).").min(0.0))
            .param(boolean("clear", "Remove the lifecycle (and put back the look it had before)."))
            .returns("{count, updated, missing, entities: [{id, state, since, next_due_day}], now_day}")
            .run(set_lifecycle),
        Tool::new("lifecycle_presets", "world streaming", "The lifecycle presets: each one's states, rules {from, to, after_days, chance, set} and what entering each state changes. Built in from rules/lifecycle.json; a file of the same name in the working directory adds a game's own.")
            .returns("{presets: {name: {about, initial, damaged, rules, states}}}")
            .run(|_, _| Ok(json!({"presets": Library::get().json(), "note": "days are simulated days of the home planet. chance is rolled once per entry into the from state; when it fails, the next rule from that state is tried."}))),
        Tool::new("damage_entity", "world streaming", "Damage entities with a lifecycle: they go into their damaged state now (the preset's 'damaged' state, or state) and their rules take it from there (a storefront is boarded up, then repaired). Obeys the destruction profile's causes. An entity without a lifecycle needs preset.")
            .param(int("id", "Entity id.").min(0.0))
            .param(arr("ids", "Entity ids."))
            .param(obj("filter", "Entities matching a query_entities filter."))
            .param(string("state", "State to put them in (default: the preset's damaged state, else \"damaged\")."))
            .param(string("preset", "Lifecycle preset for entities that have none yet (for example storefront)."))
            .param(string("cause", "What did it (default script); the destruction profile must allow it.").choices(crate::destruction::CAUSES))
            .returns("{damaged: [{id, from, to}], no_lifecycle, missing, cause, now_day}")
            .run(damage_entity),
        Tool::new("skip_time", "world streaming", "Move the simulation clock on by days and/or hours at once (sky, orbits, seasons and weather follow). Live lifecycles catch up at once; unloaded cells catch up as they load. The way to see what three days do to a damaged town.")
            .param(num("days", "Days of the home planet to skip.").range(0.0, 3650.0))
            .param(num("hours", "Hours to skip (added to days).").range(0.0, 87_600.0))
            .returns("{skipped_days, day, time_of_day, now_day}")
            .run(skip_time),
    ]
}
