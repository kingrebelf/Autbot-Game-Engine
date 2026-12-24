//! Prefabs: a group of entities (with hierarchy, scripts, data, lights and materials) saved to
//! `prefabs/<name>.json` relative to a pivot, and spawned again as many times as wanted.
//!
//! File format (`autbot_prefab: 1`): `{name, pivot, entities}` where every entity is a normal entity whose
//! `id` is a local node number (1, 2, ...), whose `parent` is a local node number (0 for the root) and whose
//! transform is relative to the pivot (translation only: the pivot frame is not rotated). Node 1 is the root.
//!
//! Spawned entities carry the tag `prefab:<name>` and `data.prefab = {name, path, node, instance}`
//! (`instance` is the id of the instance's root). `update_prefab` uses that to push a changed prefab to
//! every instance; a field an instance changed itself (it differs from the old prefab) is an override and
//! is kept.

use super::xform::{self, quat_from_deg, Trs};
use crate::scene::Entity;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const DIR: &str = "prefabs";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefab {
    pub autbot_prefab: u32,
    pub name: String,
    /// world point the prefab was made around (for information)
    pub pivot: [f32; 3],
    pub entities: Vec<Entity>,
}

/// A prefab name is a file name: letters, digits, `_`, `-`, `.` and spaces.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.trim().is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_alphanumeric() || "_-. ".contains(c)) && !name.starts_with('.');
    if !ok {
        return Err(format!("prefab name '{name}' must be 1-100 letters, digits, '_', '-', '.' or spaces (it becomes prefabs/<name>.json)"));
    }
    crate::robust::check_not_reserved(name)
}

pub fn default_path(name: &str) -> String {
    format!("{DIR}/{name}.json")
}

/// Turn world entities into a prefab. `roots` are the chosen entities; their descendants come too. With
/// several roots the first is the prefab's root and the others become its children.
pub fn build(ents: &[Entity], name: &str, roots: &[u32]) -> Result<Prefab, String> {
    let tops = xform::top_level(ents, roots);
    if tops.is_empty() {
        return Err("create_prefab: no entities (pass ids or select some first)".into());
    }
    let order = xform::with_descendants(ents, &tops);
    let by: HashMap<u32, &Entity> = ents.iter().map(|e| (e.id, e)).collect();
    let root = by.get(&tops[0]).ok_or(format!("no entity {}", tops[0]))?;
    let pivot = Vec3::from(root.position);
    let local: HashMap<u32, u32> = order.iter().enumerate().map(|(i, id)| (*id, i as u32 + 1)).collect();
    let mut out = vec![];
    for id in &order {
        let Some(e) = by.get(id) else { continue };
        let mut c = (*e).clone();
        c.id = local[id];
        c.parent = if c.id == 1 { 0 } else { local.get(&e.parent).copied().unwrap_or(1) };
        c.position = (Vec3::from(e.position) - pivot).to_array();
        c.velocity = [0.0; 3];
        strip_instance(&mut c);
        out.push(c);
    }
    Ok(Prefab { autbot_prefab: 1, name: name.to_string(), pivot: pivot.to_array(), entities: out })
}

/// Remove what marks an entity as part of an instance (a prefab made from an instance is a new prefab).
fn strip_instance(e: &mut Entity) {
    e.tags.retain(|t| !t.starts_with("prefab:"));
    if let Some(m) = e.data.as_object_mut() {
        m.remove("prefab");
        if m.is_empty() {
            e.data = Value::Null;
        }
    }
}

pub fn parse(text: &str) -> Result<Prefab, String> {
    let p: Prefab = serde_json::from_str(text).map_err(|e| format!("not a prefab file: {e}"))?;
    if p.entities.is_empty() {
        return Err("prefab has no entities".into());
    }
    let ids: HashSet<u32> = p.entities.iter().map(|e| e.id).collect();
    if ids.len() != p.entities.len() || p.entities[0].id != 1 {
        return Err("prefab entities need distinct ids and the root first with id 1".into());
    }
    Ok(p)
}

/// Placement of an instance: the matrix from prefab space to the world.
pub fn placement(position: Vec3, rotation: Quat, scale: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(scale, rotation, position)
}

fn mark(e: &mut Entity, name: &str, path: &str, node: u32, instance: u32) {
    let tag = format!("prefab:{name}");
    if !e.tags.contains(&tag) {
        e.tags.push(tag);
    }
    let info = json!({"name": name, "path": path, "node": node, "instance": instance});
    match &mut e.data {
        Value::Object(m) => {
            m.insert("prefab".into(), info);
        }
        Value::Null => e.data = json!({"prefab": info}),
        _ => {} // data that is not an object cannot carry the link: this entity will not be updated
    }
}

/// Add one instance of `p` to the world at `place`. Returns the new ids (root first).
pub fn instantiate(ents: &mut Vec<Entity>, next: &mut u32, p: &Prefab, path: &str, place: Mat4, body: &str) -> Vec<u32> {
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut ids = vec![];
    let mut root_id = 0;
    for src in &p.entities {
        let mut e = src.clone();
        let id = xform::next_id(ents, *next);
        *next = id;
        e.id = id;
        e.parent = map.get(&src.parent).copied().unwrap_or(0);
        e.body = body.to_string();
        xform::set_matrix(&mut e, place * Trs::of(src).matrix());
        e.sanitize();
        if root_id == 0 {
            root_id = id;
        }
        if e.name.is_empty() || e.name == src.name {
            e.name = if src.name.is_empty() { format!("{}_{}", p.name, id) } else { format!("{}_{}", src.name, id) };
        }
        mark(&mut e, &p.name, path, src.id, root_id);
        map.insert(src.id, id);
        ids.push(id);
        ents.push(e);
    }
    ids
}

/// `(instance root id, node -> entity index)` of every instance of the prefab at `path` in the world.
pub fn instances(ents: &[Entity], path: &str) -> Vec<(u32, HashMap<u32, usize>)> {
    let mut by: HashMap<u32, HashMap<u32, usize>> = HashMap::new();
    for (i, e) in ents.iter().enumerate() {
        let pf = &e.data["prefab"];
        if pf["path"].as_str() == Some(path) && let (Some(node), Some(inst)) = (pf["node"].as_u64(), pf["instance"].as_u64()) {
            by.entry(inst as u32).or_default().insert(node as u32, i);
        }
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by_key(|(k, _)| *k);
    v
}

const SKIP: &[&str] = &["id", "parent", "position", "rotation", "scale", "tags", "data", "name", "body", "velocity"];

fn close_trs(a: Mat4, b: Mat4) -> bool {
    a.abs_diff_eq(b, 1e-3 * a.abs().to_cols_array().iter().fold(1.0f32, |m, x| m.max(*x)))
}

#[derive(Debug, Default)]
pub struct PushReport {
    pub instances: usize,
    pub updated: usize,
    pub added: Vec<u32>,
    pub removed: Vec<u32>,
    pub kept_overrides: usize,
}

/// Bring every instance of the prefab at `path` from `old` (what the instances were made from, if known) to
/// `new`. Fields equal to the old prefab take the new value; fields the instance changed are kept. Without
/// `old`, every field takes the new value except the placement of the root.
pub fn push(ents: &mut Vec<Entity>, next: &mut u32, path: &str, old: Option<&Prefab>, new: &Prefab) -> PushReport {
    let mut rep = PushReport::default();
    let insts = instances(ents, path);
    let mut gone: HashSet<u32> = HashSet::new();
    let mut fresh: Vec<Entity> = vec![];
    for (inst, nodes) in insts {
        rep.instances += 1;
        let Some(&ri) = nodes.get(&1) else { continue };
        let old_root = old.and_then(|o| o.entities.first()).unwrap_or(&new.entities[0]);
        // prefab space -> world, from where the instance's root is now
        let place = xform::matrix(&ents[ri]) * Trs::of(old_root).matrix().inverse();
        let mut node_ids: HashMap<u32, u32> = nodes.iter().map(|(n, &i)| (*n, ents[i].id)).collect();
        for src in &new.entities {
            let prev = old.and_then(|o| o.entities.iter().find(|e| e.id == src.id));
            match nodes.get(&src.id) {
                Some(&i) => {
                    let cur = serde_json::to_value(&ents[i]).unwrap_or_default();
                    let mut out = cur.clone();
                    let newv = serde_json::to_value(src).unwrap_or_default();
                    let prevv = prev.map(|p| serde_json::to_value(p).unwrap_or_default());
                    if let (Some(nm), Some(om)) = (newv.as_object(), out.as_object_mut()) {
                        let mut keys: HashSet<&String> = nm.keys().collect();
                        if let Some(pm) = prevv.as_ref().and_then(|p| p.as_object()) {
                            keys.extend(pm.keys());
                        }
                        for k in keys {
                            if SKIP.contains(&k.as_str()) {
                                continue;
                            }
                            let was = prevv.as_ref().map(|p| p.get(k).cloned().unwrap_or(Value::Null));
                            let now = cur.get(k).cloned().unwrap_or(Value::Null);
                            let overridden = was.as_ref().is_some_and(|w| *w != now);
                            if overridden {
                                rep.kept_overrides += 1;
                                continue;
                            }
                            match nm.get(k) {
                                Some(v) => {
                                    om.insert(k.clone(), v.clone());
                                }
                                None => {
                                    om.remove(k);
                                }
                            }
                        }
                    }
                    let mut e: Entity = serde_json::from_value(out).unwrap_or_else(|_| ents[i].clone());
                    // transform: kept if the instance moved it relative to the old prefab
                    let expected_old = prev.map(|p| place * Trs::of(p).matrix());
                    let moved_by_hand = src.id != 1 && expected_old.is_some_and(|m| !close_trs(m, xform::matrix(&ents[i])));
                    if moved_by_hand {
                        rep.kept_overrides += 1;
                    } else if src.id != 1 || prev.is_none() || Trs::of(prev.unwrap()) != Trs::of(src) {
                        xform::set_matrix(&mut e, place * Trs::of(src).matrix());
                    }
                    e.sanitize();
                    if !same(&e, &ents[i]) {
                        rep.updated += 1;
                    }
                    ents[i] = e;
                }
                None => {
                    let mut e = src.clone();
                    let id = xform::next_id(ents, (*next).max(fresh.iter().map(|f| f.id).max().unwrap_or(0)));
                    *next = id;
                    e.id = id;
                    e.body = ents[ri].body.clone();
                    xform::set_matrix(&mut e, place * Trs::of(src).matrix());
                    e.sanitize();
                    e.name = format!("{}_{}", if src.name.is_empty() { &new.name } else { &src.name }, id);
                    mark(&mut e, &new.name, path, src.id, inst);
                    node_ids.insert(src.id, id);
                    rep.added.push(id);
                    fresh.push(e);
                }
            }
        }
        // parents follow the new prefab
        for src in &new.entities {
            let Some(&id) = node_ids.get(&src.id) else { continue };
            let par = node_ids.get(&src.parent).copied().unwrap_or(0);
            if let Some(e) = ents.iter_mut().chain(fresh.iter_mut()).find(|e| e.id == id) && src.id != 1 {
                e.parent = par;
            }
        }
        for (node, &i) in &nodes {
            if !new.entities.iter().any(|e| e.id == *node) {
                gone.insert(ents[i].id);
            }
        }
    }
    ents.extend(fresh);
    ents.retain(|e| !gone.contains(&e.id));
    rep.removed = gone.into_iter().collect();
    rep.removed.sort_unstable();
    rep
}

/// Rotation/scale/position of a spawn as a placement matrix.
pub fn spawn_place(position: Vec3, rotation: [f32; 3], scale: Vec3) -> Mat4 {
    placement(position, quat_from_deg(rotation), scale)
}

impl PartialEq for Prefab {
    fn eq(&self, other: &Self) -> bool {
        serde_json::to_value(self).ok() == serde_json::to_value(other).ok()
    }
}

/// Entity has no PartialEq; compare what would be saved.
fn same(a: &Entity, b: &Entity) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(id: u32, parent: u32, p: [f32; 3]) -> Entity {
        Entity { id, parent, position: p, ..Default::default() }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    fn sample() -> Vec<Entity> {
        let mut v = vec![ent(10, 0, [100.0, 5.0, 50.0]), ent(11, 10, [101.0, 6.0, 50.0]), ent(12, 11, [101.0, 7.0, 50.0]), ent(13, 0, [0.0; 3])];
        v[0].name = "house".into();
        v[0].script = "fn update(dt) {}".into();
        v[1].name = "lamp".into();
        v[1].light = Some(Default::default());
        v[1].material = "iron".into();
        v[2].data = json!({"hp": 3});
        v
    }

    #[test]
    fn round_trip_through_a_file() {
        let v = sample();
        let p = build(&v, "house", &[10]).unwrap();
        assert_eq!(p.entities.len(), 3);
        assert_eq!(p.entities[0].id, 1);
        assert_eq!(p.entities[1].parent, 1);
        assert_eq!(p.entities[2].parent, 2);
        assert!(close(p.entities[1].position, [1.0, 1.0, 0.0]));
        let text = serde_json::to_string_pretty(&p).unwrap();
        let back = parse(&text).unwrap();
        assert_eq!(back, p);
        // spawn twice, the second turned 90 degrees and twice the size
        let mut w: Vec<Entity> = vec![ent(1, 0, [0.0; 3])];
        let mut next = 1;
        let a = instantiate(&mut w, &mut next, &back, "prefabs/house.json", spawn_place(Vec3::new(0.0, 0.0, 0.0), [0.0; 3], Vec3::ONE), "");
        let b = instantiate(&mut w, &mut next, &back, "prefabs/house.json", spawn_place(Vec3::new(10.0, 0.0, 0.0), [90.0, 0.0, 0.0], Vec3::splat(2.0)), "");
        assert_eq!(a, vec![2, 3, 4]);
        assert_eq!(b, vec![5, 6, 7]);
        let g = |id: u32| w.iter().find(|e| e.id == id).unwrap().clone();
        assert_eq!(g(3).parent, 2);
        assert_eq!(g(4).parent, 3);
        assert_eq!(g(6).parent, 5);
        assert!(close(g(3).position, [1.0, 1.0, 0.0]));
        let expect = (Vec3::new(10.0, 0.0, 0.0) + quat_from_deg([90.0, 0.0, 0.0]) * Vec3::new(2.0, 2.0, 0.0)).to_array();
        assert!(close(g(6).position, expect), "{:?} {expect:?}", g(6).position);
        assert!(close(g(6).scale, [2.0; 3]));
        assert_eq!(g(3).material, "iron");
        assert!(g(3).light.is_some());
        assert_eq!(g(2).script, "fn update(dt) {}");
        assert_eq!(g(4).data["hp"], 3);
        assert_eq!(g(4).data["prefab"]["node"], 3);
        assert_eq!(g(7).data["prefab"]["instance"], 5);
        assert!(g(5).tags.contains(&"prefab:house".to_string()));
        assert_eq!(instances(&w, "prefabs/house.json").len(), 2);
        // a prefab made from an instance does not keep the link
        let again = build(&w, "copy", &[5]).unwrap();
        assert!(again.entities.iter().all(|e| e.tags.is_empty() && e.data.get("prefab").is_none()));
    }

    #[test]
    fn several_roots_hang_under_the_first() {
        let v = sample();
        let p = build(&v, "pair", &[13, 10]).unwrap();
        assert_eq!(p.entities.len(), 4);
        assert_eq!(p.entities[0].parent, 0);
        assert!(p.entities[1..].iter().all(|e| e.parent != 0));
        assert!(check_name("my house-2").is_ok());
        assert!(check_name("../x").is_err() && check_name("").is_err() && check_name("a/b").is_err());
    }

    #[test]
    fn update_pushes_changes_and_keeps_overrides() {
        let v = sample();
        let old = build(&v, "house", &[10]).unwrap();
        let mut w: Vec<Entity> = vec![];
        let mut next = 0;
        let path = "prefabs/house.json";
        let a = instantiate(&mut w, &mut next, &old, path, spawn_place(Vec3::new(50.0, 0.0, 0.0), [0.0; 3], Vec3::ONE), "");
        let b = instantiate(&mut w, &mut next, &old, path, spawn_place(Vec3::new(-50.0, 0.0, 0.0), [0.0; 3], Vec3::ONE), "");
        // instance b painted its lamp red by hand
        w.iter_mut().find(|e| e.id == b[1]).unwrap().color = [1.0, 0.0, 0.0];
        // the prefab changes: the lamp turns blue and moves up, the leaf node goes, a new node comes
        let mut new = old.clone();
        new.entities[1].color = [0.0, 0.0, 1.0];
        new.entities[1].position[1] += 1.0;
        new.entities.retain(|e| e.id != 3);
        new.entities.push(Entity { id: 4, parent: 1, mesh: "sphere".into(), position: [0.0, 3.0, 0.0], ..Default::default() });
        let r = push(&mut w, &mut next, path, Some(&old), &new);
        assert_eq!(r.instances, 2);
        assert_eq!(r.removed, vec![a[2], b[2]]);
        assert_eq!(r.added.len(), 2);
        let g = |id: u32| w.iter().find(|e| e.id == id).unwrap().clone();
        assert_eq!(g(a[1]).color, [0.0, 0.0, 1.0]);
        assert_eq!(g(b[1]).color, [1.0, 0.0, 0.0], "override kept");
        assert!(close(g(a[1]).position, [51.0, 2.0, 0.0]), "{:?}", g(a[1]).position);
        assert!(close(g(a[0]).position, [50.0, 0.0, 0.0]), "the instance stays where it was placed");
        let added = g(r.added[0]);
        assert_eq!(added.parent, a[0]);
        assert!(close(added.position, [50.0, 3.0, 0.0]));
        assert_eq!(added.data["prefab"]["instance"], a[0]);
    }
}
