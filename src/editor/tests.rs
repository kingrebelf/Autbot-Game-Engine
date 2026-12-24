//! Journal tests on a plain-data world (no GPU, no engine).

use super::journal::*;
use super::workspaces::{Region, Workspace};
use super::*;
use crate::scene::Entity;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct World {
    entities: Vec<Entity>,
    stamps: Vec<Value>,
    scripts: Vec<(String, String)>,
    settings: Map<String, Value>,
    universe: Value,
    plans: Map<String, Value>,
    next_id: u32,
    /// Entities the world store would hold.
    far: Vec<Entity>,
}

impl World {
    fn new() -> Self {
        let mut w = World::default();
        w.settings.insert("time_of_day".into(), json!(12.0));
        w.settings.insert("tree_distance".into(), json!(2000.0));
        w.universe = json!({"name": "default"});
        w
    }
    fn spawn(&mut self, mesh: &str, x: f32, z: f32) -> u32 {
        self.next_id += 1;
        self.entities.push(Entity { id: self.next_id, mesh: mesh.into(), position: [x, 0.0, z], ..Default::default() });
        self.next_id
    }
    fn get(&self, id: u32) -> Option<&Entity> {
        self.entities.iter().find(|e| e.id == id)
    }
    fn get_mut(&mut self, id: u32) -> &mut Entity {
        self.entities.iter_mut().find(|e| e.id == id).unwrap()
    }
    fn stamp(&mut self, x: f32, z: f32) {
        self.stamps.push(json!({"x": x, "z": z, "radius": 10.0, "height": 50.0, "kind": 0.0, "falloff": 5.0}));
    }
}

impl Doc for World {
    fn visit_entities(&self, f: &mut dyn FnMut(&Entity)) {
        self.entities.iter().for_each(f);
    }
    fn entity(&self, id: u32) -> Option<Entity> {
        self.get(id).cloned()
    }
    fn stored(&self, ids: &HashSet<u32>) -> Vec<Entity> {
        self.far.iter().filter(|e| ids.contains(&e.id)).cloned().collect()
    }
    fn put_entities(&mut self, es: Vec<Entity>) {
        for e in es {
            match self.entities.iter_mut().find(|x| x.id == e.id) {
                Some(x) => *x = e,
                None => self.entities.push(e),
            }
        }
    }
    fn remove_entities(&mut self, ids: &HashSet<u32>) {
        self.entities.retain(|e| !ids.contains(&e.id));
    }
    fn stamps(&self) -> Vec<Value> {
        self.stamps.clone()
    }
    fn set_stamps(&mut self, s: Vec<Value>) -> Result<(), String> {
        self.stamps = s;
        Ok(())
    }
    fn scripts(&self) -> Vec<(String, String)> {
        self.scripts.clone()
    }
    fn set_script(&mut self, name: &str, src: Option<&str>) {
        self.scripts.retain(|(n, _)| n != name);
        if let Some(s) = src {
            self.scripts.push((name.into(), s.into()));
        }
    }
    fn settings(&self) -> Value {
        Value::Object(self.settings.clone())
    }
    fn set_settings(&mut self, changes: &Map<String, Value>) -> Result<(), String> {
        for (k, v) in changes {
            self.settings.insert(k.clone(), v.clone());
        }
        Ok(())
    }
    fn section(&self, name: &str) -> Value {
        match name {
            "universe" => self.universe.clone(),
            "plans" => Value::Object(self.plans.clone()),
            _ => Value::Null,
        }
    }
    fn set_section(&mut self, name: &str, v: &Value) -> Result<(), String> {
        if name == "universe" {
            self.universe = v.clone();
        } else if v.is_null() {
            self.plans.remove(name);
        } else {
            self.plans.insert(name.into(), v.clone());
        }
        Ok(())
    }
}

fn full() -> Scope {
    Scope::Full { sections: vec!["universe"] }
}

fn meta(a: &str) -> Meta {
    Meta { author: a.into(), workspace: String::new() }
}

/// What `editor::journaled` does for the engine: capture, change, diff, check claims, record.
fn edit(j: &mut Journal, w: &mut World, author: &str, workspace: &str, scope: Scope, f: impl FnOnce(&mut World)) -> Result<Option<u64>, String> {
    let pre = j.pre(w, &scope);
    f(w);
    let items = j.post(w, pre, HashMap::new());
    let m = Meta { author: author.into(), workspace: workspace.into() };
    if !items.is_empty()
        && let Err(e) = check_claims(&j.workspaces, &m, &items) {
            let refs: Vec<&Item> = items.iter().collect();
            Journal::apply(w, &refs, true)?;
            return Err(e);
        }
    Ok(j.record("test", &json!({}), &m, items))
}

#[test]
fn undo_redo_spawn() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let mut id = 0;
    let seq = edit(&mut j, &mut w, "agent", "", Scope::Spawn, |w| id = w.spawn("cube", 1.0, 2.0)).unwrap();
    assert_eq!(seq, Some(1));
    assert_eq!(j.changes[0].summary()["entities"]["added"], 1);
    j.undo(&mut w, 1, None, false).unwrap();
    assert!(w.get(id).is_none());
    j.redo(&mut w, 1).unwrap();
    assert_eq!(w.get(id).unwrap().mesh, "cube");
    assert!(j.redo(&mut w, 1).is_err(), "nothing left to redo");
}

#[test]
fn undo_redo_update_and_delete_keep_ids() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let a = w.spawn("cube", 0.0, 0.0);
    let b = w.spawn("sphere", 5.0, 5.0);
    edit(&mut j, &mut w, "agent", "", Scope::Entity(a), |w| w.get_mut(a).color = [1.0, 0.0, 0.0]).unwrap();
    edit(&mut j, &mut w, "agent", "", full(), |w| w.entities.retain(|e| e.id != b)).unwrap();
    assert!(w.get(b).is_none());
    j.undo(&mut w, 1, None, false).unwrap();
    assert_eq!(w.get(b).unwrap().mesh, "sphere", "deleted entity respawned with its id");
    j.undo(&mut w, 1, None, false).unwrap();
    assert_eq!(w.get(a).unwrap().color, [0.8, 0.8, 0.8]);
    j.redo(&mut w, 2).unwrap();
    assert_eq!(w.get(a).unwrap().color, [1.0, 0.0, 0.0]);
    assert!(w.get(b).is_none());
}

#[test]
fn unchanged_calls_record_nothing_and_changes_outside_the_journal_are_not_blamed() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let a = w.spawn("cube", 0.0, 0.0);
    let b = w.spawn("cube", 3.0, 0.0);
    assert_eq!(edit(&mut j, &mut w, "agent", "", full(), |_| {}).unwrap(), None);
    // physics moves b between calls: the next call must not record that as its own change
    w.get_mut(b).position[1] = 7.0;
    edit(&mut j, &mut w, "agent", "", full(), |w| w.get_mut(a).name = "hut".into()).unwrap();
    assert_eq!(j.changes.len(), 1);
    assert_eq!(j.changes[0].items.len(), 1);
    assert_eq!(j.changes[0].items[0].key, Key::Entity(a));
}

#[test]
fn undo_redo_terrain_scripts_settings_sections() {
    let (mut j, mut w) = (Journal::default(), World::new());
    w.stamp(0.0, 0.0);
    edit(&mut j, &mut w, "agent", "", full(), |w| w.stamp(100.0, 0.0)).unwrap();
    edit(&mut j, &mut w, "agent", "", full(), |w| {
        w.stamps.pop();
        w.stamps.pop();
    })
    .unwrap(); // undo_terrain twice
    assert!(w.stamps.is_empty());
    j.undo(&mut w, 1, None, false).unwrap();
    assert_eq!(w.stamps.len(), 2);
    j.undo(&mut w, 1, None, false).unwrap();
    assert_eq!(w.stamps.len(), 1);
    assert_eq!(w.stamps[0]["x"], 0.0);
    j.redo(&mut w, 1).unwrap();
    assert_eq!(w.stamps.len(), 2);

    edit(&mut j, &mut w, "agent", "", full(), |w| {
        w.scripts.push(("rain".into(), "fn update(dt) {}".into()));
        w.settings.insert("tree_distance".into(), json!(5000.0));
        w.universe = json!({"name": "other"});
    })
    .unwrap();
    let s = j.changes.last().unwrap().summary();
    assert_eq!(s["scripts"], json!(["rain"]));
    assert_eq!(s["settings"], json!(["tree_distance"]));
    assert_eq!(s["sections"], json!(["universe"]));
    j.undo(&mut w, 1, None, false).unwrap();
    assert!(w.scripts.is_empty());
    assert_eq!(w.settings["tree_distance"], 2000.0);
    assert_eq!(w.universe["name"], "default");
    assert!(j.undone.len() == 1, "a new change cleared the redo of the terrain step");
}

#[test]
fn batch_is_one_step() {
    let (mut j, mut w) = (Journal::default(), World::new());
    // a batch is one outer call: one capture around many edits
    edit(&mut j, &mut w, "agent", "", full(), |w| {
        for i in 0..50 {
            w.spawn("cube", i as f32, 0.0);
        }
        w.stamp(1.0, 1.0);
    })
    .unwrap();
    assert_eq!(j.changes.len(), 1);
    j.undo(&mut w, 1, None, false).unwrap();
    assert!(w.entities.is_empty() && w.stamps.is_empty());
}

#[test]
fn transactions_commit_as_one_step_and_abort_reverts() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let keep = w.spawn("cube", 0.0, 0.0);
    j.begin("bob", "harbour").unwrap();
    assert!(j.begin("bob", "again").is_err());
    edit(&mut j, &mut w, "bob", "", Scope::Spawn, |w| {
        w.spawn("pier", 1.0, 0.0);
    })
    .unwrap();
    edit(&mut j, &mut w, "bob", "", Scope::Entity(keep), |w| w.get_mut(keep).name = "crane".into()).unwrap();
    let c = j.commit("bob").unwrap();
    assert_eq!(c["changes"], 2);
    assert_eq!(j.changes[0].txn, j.changes[1].txn);
    let r = j.undo(&mut w, 1, None, false).unwrap();
    assert_eq!(r["undone"].as_array().unwrap().len(), 2, "both changes in one step");
    assert_eq!(w.entities.len(), 1);
    assert_eq!(w.get(keep).unwrap().name, "");

    j.begin("bob", "bad idea").unwrap();
    edit(&mut j, &mut w, "bob", "", full(), |w| {
        w.entities.clear();
        w.stamp(5.0, 5.0);
    })
    .unwrap();
    let r = j.abort(&mut w, "bob", false).unwrap();
    assert_eq!(r["reverted"], 1);
    assert_eq!(w.entities.len(), 1);
    assert!(w.stamps.is_empty());
    assert!(j.open_txn("bob").is_none());
    assert!(j.changes.is_empty(), "aborted changes are forgotten");
}

#[test]
fn rollback_by_author_without_and_with_conflict() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let mut ids = vec![];
    edit(&mut j, &mut w, "alice", "", Scope::Spawn, |w| ids.push(w.spawn("tower", 0.0, 0.0))).unwrap();
    edit(&mut j, &mut w, "bob", "", Scope::Spawn, |w| ids.push(w.spawn("wall", 9.0, 0.0))).unwrap();
    edit(&mut j, &mut w, "alice", "", full(), |w| w.stamp(0.0, 0.0)).unwrap();
    // no conflict: alice's tower and stamp go, bob's wall stays
    let sel = j.select(Some("alice"), None, None, None);
    assert_eq!(sel.len(), 2);
    let pre = j.pre(&w, &full());
    let (seqs, conflicts) = j.revert(&mut w, &sel, false, false).unwrap();
    let items = j.post(&w, pre, HashMap::new());
    assert!(conflicts.is_empty());
    let by = j.record("rollback_changes", &json!({}), &meta("lead"), items).unwrap();
    j.mark_reverted(&seqs, by);
    assert!(w.get(ids[0]).is_none() && w.get(ids[1]).is_some() && w.stamps.is_empty());
    assert!(j.select(Some("alice"), None, None, None).is_empty(), "reverted changes are not picked again");
    // the rollback is itself undoable
    j.undo(&mut w, 1, None, false).unwrap();
    assert!(w.get(ids[0]).is_some() && w.stamps.len() == 1);
    assert_eq!(j.select(Some("alice"), None, None, None).len(), 2);

    // conflict: bob later edits alice's tower
    let tower = ids[0];
    edit(&mut j, &mut w, "bob", "", Scope::Entity(tower), |w| w.get_mut(tower).color = [0.0, 0.0, 1.0]).unwrap();
    let sel = j.select(Some("alice"), None, None, None);
    let (seqs, conflicts) = j.revert(&mut w, &sel, false, false).unwrap();
    assert!(seqs.is_empty());
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].key, format!("entity:{tower}"));
    assert_eq!(conflicts[0].later_author, "bob");
    assert!(w.get(tower).is_some(), "nothing changed");
    // partial: the stamp goes, the tower stays
    let (seqs, _) = j.revert(&mut w, &sel, false, true).unwrap();
    assert_eq!(seqs.len(), 2);
    assert!(w.get(tower).is_some() && w.stamps.is_empty());
    // force: the tower goes too
    w.stamp(0.0, 0.0);
    let (_, conflicts) = j.revert(&mut w, &sel, true, false).unwrap();
    assert_eq!(conflicts.len(), 1);
    assert!(w.get(tower).is_none());
}

#[test]
fn undo_by_author_checks_conflicts() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let a = w.spawn("cube", 0.0, 0.0);
    edit(&mut j, &mut w, "alice", "", Scope::Entity(a), |w| w.get_mut(a).name = "a".into()).unwrap();
    edit(&mut j, &mut w, "bob", "", Scope::Entity(a), |w| w.get_mut(a).scale = [2.0; 3]).unwrap();
    let e = j.undo(&mut w, 1, Some("alice"), false).unwrap_err();
    assert!(e.contains("bob") && e.contains("force"), "{e}");
    j.undo(&mut w, 1, Some("alice"), true).unwrap();
    assert_eq!(w.get(a).unwrap().name, "");
    assert!(j.undo(&mut w, 1, Some("carol"), false).is_err());
}

#[test]
fn claimed_region_refuses_other_authors() {
    let (mut j, mut w) = (Journal::default(), World::new());
    j.workspaces.push(Workspace {
        name: "harbour".into(),
        owner: "alice".into(),
        description: String::new(),
        region: Some(Region::Circle { x: 0.0, z: 0.0, radius: 50.0 }),
        claimed: true,
        status: "open".into(),
        created: 0.0,
        created_seq: 0,
    });
    let e = edit(&mut j, &mut w, "bob", "", Scope::Spawn, |w| {
        w.spawn("shed", 10.0, 10.0);
    })
    .unwrap_err();
    assert!(e.contains("harbour") && e.contains("alice"), "{e}");
    assert!(w.entities.is_empty(), "the refused edit was taken back");
    // terrain inside the region too
    assert!(edit(&mut j, &mut w, "bob", "", full(), |w| w.stamp(0.0, 0.0)).is_err());
    assert!(w.stamps.is_empty());
    // outside is fine, and so is the owner, and anyone working in the workspace
    edit(&mut j, &mut w, "bob", "", Scope::Spawn, |w| {
        w.spawn("shed", 100.0, 0.0);
    })
    .unwrap();
    edit(&mut j, &mut w, "alice", "harbour", Scope::Spawn, |w| {
        w.spawn("pier", 0.0, 0.0);
    })
    .unwrap();
    edit(&mut j, &mut w, "bob", "harbour", Scope::Spawn, |w| {
        w.spawn("crate", 1.0, 0.0);
    })
    .unwrap();
    // moving something into the region counts (after position), and moving it out (before position)
    let out = w.entities[0].id;
    assert!(edit(&mut j, &mut w, "bob", "", Scope::Entity(out), |w| w.get_mut(out).position = [5.0, 0.0, 5.0]).is_err());
    assert_eq!(w.get(out).unwrap().position[0], 100.0);
    assert_eq!(j.select(None, Some("harbour"), None, None).len(), 2);
}

#[test]
fn memory_cap_drops_oldest() {
    let (mut j, mut w) = (Journal::default(), World::new());
    j.cfg.max_changes = 3;
    for i in 0..5 {
        edit(&mut j, &mut w, "agent", "", Scope::Spawn, |w| {
            w.spawn("cube", i as f32, 0.0);
        })
        .unwrap();
    }
    assert_eq!(j.changes.len(), 3);
    assert_eq!(j.evicted, 2);
    assert_eq!(j.changes[0].seq, 3);
    assert!(j.undo(&mut w, 10, None, false).is_ok());
    assert_eq!(w.entities.len(), 2, "only three steps could be undone");
    // bytes
    let (mut j, mut w) = (Journal::default(), World::new());
    j.cfg.max_bytes = 20_000;
    for _ in 0..20 {
        edit(&mut j, &mut w, "agent", "", Scope::Spawn, |w| {
            for _ in 0..5 {
                w.spawn("cube", 0.0, 0.0);
            }
        })
        .unwrap();
    }
    assert!(j.bytes <= 20_000, "{}", j.bytes);
    assert!(j.evicted > 0);
    let total: usize = j.changes.iter().map(|c| c.bytes).sum();
    assert_eq!(total, j.bytes);
}

#[test]
fn many_entities_capture_fast_and_exact() {
    let (mut j, mut w) = (Journal::default(), World::new());
    for i in 0..16_000 {
        w.spawn(if i % 2 == 0 { "cube" } else { "tree:oak" }, i as f32, 0.0);
    }
    // first capture fills the shadow
    edit(&mut j, &mut w, "agent", "", full(), |_| {}).unwrap();
    let t = std::time::Instant::now();
    for k in 0..10u32 {
        edit(&mut j, &mut w, "agent", "", full(), |w| w.get_mut(100 + k).position[1] = 3.0).unwrap();
    }
    let per = t.elapsed().as_secs_f64() / 10.0;
    eprintln!("full capture of 16k entities: {:.2} ms per call", per * 1000.0);
    assert_eq!(j.changes.len(), 10);
    assert!(j.changes.iter().all(|c| c.items.len() == 1));
    // generous bound (debug builds and a busy machine); release is a few ms
    assert!(per < 0.5, "full capture of 16k entities took {per}s");
}

#[test]
fn strip_meta_takes_off_agent_and_workspace() {
    assert!(strip_meta(&json!({"mesh": "cube"})).unwrap().is_none());
    let (p, m) = strip_meta(&json!({"mesh": "cube", "_agent": "builder-1", "_workspace": "harbour"})).unwrap().unwrap();
    assert_eq!(p, json!({"mesh": "cube"}));
    assert_eq!(m.agent.as_deref(), Some("builder-1"));
    assert_eq!(m.workspace.as_deref(), Some("harbour"));
    assert!(strip_meta(&json!({"_agent": 5})).is_err());
    // every tool accepts them: the registry validates after they are stripped
    let (p, _) = strip_meta(&json!({"_agent": "a"})).unwrap().unwrap();
    crate::tools::find("get_state").unwrap().validate(&p).unwrap();
}

#[test]
fn mutating_flags_follow_the_registry() {
    let f = |n: &str| mutates(crate::tools::find(n).unwrap_or_else(|| panic!("{n}")));
    for n in [
        "spawn_entity", "update_entity", "delete_entity", "update_entities", "delete_entities", "batch", "scatter", "edit_terrain", "undo_terrain", "set_script",
        "set_settings", "load_scene", "plan_settlement", "clear_settlement", "fell_tree", "clear_area", "set_light", "spawn_light", "set_terrain", "define_body",
        "command", "run_script", "apply_impulse", "load_game", "set_destruction",
    ] {
        assert!(f(n), "{n} should be journaled");
    }
    for n in ["get_state", "screenshot", "set_camera", "set_input", "query_entities", "undo", "redo", "history", "rollback_changes", "workspace_create", "wait", "poll_events", "define_action", "save_scene"] {
        assert!(!f(n), "{n} should not be journaled");
    }
    let s = |n: &str, p: Value| scope(crate::tools::find(n).unwrap(), &p);
    assert_eq!(s("spawn_entity", json!({"mesh": "cube"})), Scope::Spawn);
    assert_eq!(s("update_entity", json!({"id": 4})), Scope::Entity(4));
    assert_eq!(s("set_terrain", json!({})), Scope::Full { sections: vec!["universe"] });
    assert_eq!(s("batch", json!({})), Scope::Full { sections: vec!["universe", "destruction", "plans"] });
    assert_eq!(s("plan_settlement", json!({})), Scope::Full { sections: vec!["plans"] });
    assert_eq!(s("edit_terrain", json!({})), Scope::Full { sections: vec![] });
}

#[test]
fn history_lists_newest_first_with_details() {
    let (mut j, mut w) = (Journal::default(), World::new());
    edit(&mut j, &mut w, "alice", "", Scope::Spawn, |w| {
        w.spawn("cube", 0.0, 0.0);
    })
    .unwrap();
    edit(&mut j, &mut w, "bob", "", full(), |w| w.stamp(1.0, 2.0)).unwrap();
    let h = j.history(10, None, None);
    assert_eq!(h[0]["author"], "bob");
    assert!(h[0]["keys"][0].as_str().unwrap().starts_with("terrain:flatten@1,2"));
    assert_eq!(j.history(10, Some("alice"), None).len(), 1);
    let full = j.find(1).unwrap().to_json(true);
    assert_eq!(full["items"][0]["after"]["mesh"], "cube");
    assert!(full["items"][0]["before"].is_null());
}

#[test]
fn unloaded_entities_are_part_of_a_change() {
    let ent = |id: u32, name: &str| Entity { id, name: name.into(), ..Default::default() };
    let mut j = Journal::default();
    let mut w = World::new();
    w.entities = vec![ent(1, "stays"), ent(2, "goes away"), ent(3, "deleted")];
    w.far = vec![ent(10, "edited"), ent(11, "deleted far"), ent(12, "comes back")];
    let pre = j.pre(&w, &full());
    // 2 is unloaded and 12 loaded (no change), 3 and 11 are deleted, 10 is renamed, 13 is spawned far away
    w.entities = vec![ent(1, "stays"), ent(12, "comes back")];
    w.far = vec![ent(10, "renamed"), ent(2, "goes away"), ent(13, "new")];
    let noted = HashMap::from([(10, Some(ent(10, "edited"))), (11, Some(ent(11, "deleted far"))), (12, Some(ent(12, "comes back"))), (2, None), (13, None)]);
    let mut items = j.post(&w, pre, noted);
    items.sort_by(|a, b| a.key.cmp(&b.key));
    let name = |p: &Option<Payload>| match p {
        Some(Payload::Entity(e)) => e.name.clone(),
        _ => String::new(),
    };
    let got: Vec<(String, String, String)> = items.iter().map(|i| (i.key.label(), name(&i.before), name(&i.after))).collect();
    let want = [("entity:3", "deleted", ""), ("entity:10", "edited", "renamed"), ("entity:11", "deleted far", ""), ("entity:13", "", "new")];
    assert_eq!(got, want.map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())));
    // adding one far away is one addition, whatever else is live
    let pre = j.pre(&w, &Scope::Spawn);
    w.far.push(ent(14, "far spawn"));
    let items = j.post(&w, pre, HashMap::from([(14, None)]));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].key.label(), "entity:14");
}

#[test]
fn undoing_a_town_is_quick() {
    let mut w = World::new();
    let n = 40_000;
    let items: Vec<Item> = (1..=n)
        .flat_map(|id| {
            let e = Entity { id, ..Default::default() };
            let s = json!({"x": id, "z": 0, "kind": 0.0, "radius": 5.0});
            w.stamps.push(s.clone());
            [Item { key: Key::Entity(id), before: Some(Payload::Entity(Box::new(e))), after: None }, Item { key: Key::Stamp(s.to_string()), before: None, after: Some(Payload::Json(s)) }]
        })
        .collect();
    let refs: Vec<&Item> = items.iter().collect();
    struct Count(World, usize);
    impl Doc for Count {
        fn visit_entities(&self, _: &mut dyn FnMut(&Entity)) {}
        fn entity(&self, _: u32) -> Option<Entity> {
            None
        }
        fn put_entities(&mut self, es: Vec<Entity>) {
            self.1 += es.len();
        }
        fn remove_entities(&mut self, _: &HashSet<u32>) {}
        fn stamps(&self) -> Vec<Value> {
            self.0.stamps()
        }
        fn set_stamps(&mut self, s: Vec<Value>) -> Result<(), String> {
            self.0.set_stamps(s)
        }
        fn scripts(&self) -> Vec<(String, String)> {
            vec![]
        }
        fn set_script(&mut self, _: &str, _: Option<&str>) {}
        fn settings(&self) -> Value {
            Value::Null
        }
        fn set_settings(&mut self, _: &Map<String, Value>) -> Result<(), String> {
            Ok(())
        }
        fn section(&self, _: &str) -> Value {
            Value::Null
        }
        fn set_section(&mut self, _: &str, _: &Value) -> Result<(), String> {
            Ok(())
        }
    }
    let mut d = Count(w, 0);
    let t = std::time::Instant::now();
    Journal::apply(&mut d, &refs, true).unwrap();
    assert_eq!((d.1, d.0.stamps.len()), (n as usize, 0));
    assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
}

/// Town plans are journaled one by one: undo brings a cleared plan back, and one author's town never stands in the
/// way of taking back another's.
#[test]
fn town_plans_come_and_go_with_undo() {
    let (mut j, mut w) = (Journal::default(), World::new());
    let scope = || Scope::Full { sections: vec!["plans"] };
    edit(&mut j, &mut w, "alice", "", scope(), |w| {
        w.plans.insert("plan:a".into(), json!(1));
    })
    .unwrap();
    edit(&mut j, &mut w, "bob", "", scope(), |w| {
        w.plans.insert("plan:b".into(), json!(2));
    })
    .unwrap();
    // (alice's is not the newest step, and bob's does not conflict with it)
    j.undo(&mut w, 1, Some("alice"), false).unwrap();
    assert_eq!(w.plans.keys().collect::<Vec<_>>(), ["plan:b"]);
    edit(&mut j, &mut w, "bob", "", scope(), |w| {
        w.plans.remove("plan:b");
    })
    .unwrap();
    j.undo(&mut w, 1, Some("bob"), false).unwrap();
    assert_eq!(w.plans.get("plan:b"), Some(&json!(2)));
}
