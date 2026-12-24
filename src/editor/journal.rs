//! The change journal: what every mutating tool call changed, so it can be undone, redone or rolled back.
//!
//! The journal works on anything that implements [`Doc`] (the engine does, and the tests use a plain
//! struct), so all of its logic is tested without a GPU.
//!
//! A [`Change`] is a list of [`Item`]s. Each item names one thing by a [`Key`] (an entity id, a terrain
//! edit, a global script, a setting, or a whole section such as the universe) and holds its state
//! before and after the call (`None` = it did not exist). Undo writes the `before` side back, redo the
//! `after` side. Terrain edits have no ids, so each one is keyed by its own JSON and an item adds or
//! removes one occurrence of it.
//!
//! Finding what changed is cheap: the journal keeps a shadow copy of every entity with a fingerprint
//! (see `hash.rs`). Before a call it refreshes only the entities whose fingerprint moved since (scripts
//! and physics move some every frame); after the call it compares fingerprints again, and only the
//! entities that differ are copied into the change. Tools that only add entities, or that touch one id,
//! skip the scan entirely (see [`Scope`]).

use super::hash::{fingerprint, json_len};
use super::workspaces::Workspace;
use crate::scene::Entity;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What the journal can read and write. Implemented by `Engine` (editor/mod.rs) and by the tests.
pub trait Doc {
    fn visit_entities(&self, f: &mut dyn FnMut(&Entity));
    fn entity(&self, id: u32) -> Option<Entity>;
    /// The entities with these ids that are kept outside `visit_entities` (the world store's unloaded ones).
    fn stored(&self, _ids: &HashSet<u32>) -> Vec<Entity> {
        vec![]
    }
    /// Insert or replace these entities (by id), keeping their ids.
    fn put_entities(&mut self, es: Vec<Entity>);
    fn remove_entities(&mut self, ids: &HashSet<u32>);
    /// The terrain edits, each as JSON.
    fn stamps(&self) -> Vec<Value>;
    fn set_stamps(&mut self, s: Vec<Value>) -> Result<(), String>;
    /// Global scripts (name, source).
    fn scripts(&self) -> Vec<(String, String)>;
    fn set_script(&mut self, name: &str, src: Option<&str>);
    /// Every setting as one JSON object.
    fn settings(&self) -> Value;
    /// Set these settings (the rest stay).
    fn set_settings(&mut self, changes: &Map<String, Value>) -> Result<(), String>;
    /// An opaque section captured whole: "universe" or "destruction".
    fn section(&self, name: &str) -> Value;
    fn set_section(&mut self, name: &str, v: &Value) -> Result<(), String>;
}

/// The sections captured whole when a tool can change them.
///
/// `plans` is an object with an entry for each town plan, journaled one by one (`section:plan:<name>`), so that two
/// authors' towns do not conflict.
pub const SECTIONS: [&str; 3] = ["universe", "destruction", "plans"];

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Entity(u32),
    /// A terrain edit, by its JSON.
    Stamp(String),
    Script(String),
    Setting(String),
    Section(String),
}

impl Key {
    pub fn label(&self) -> String {
        match self {
            Key::Entity(id) => format!("entity:{id}"),
            Key::Stamp(s) => format!("terrain:{}", stamp_label(s)),
            Key::Script(n) => format!("script:{n}"),
            Key::Setting(k) => format!("setting:{k}"),
            Key::Section(s) => s.clone(),
        }
    }
}

fn stamp_label(s: &str) -> String {
    let v: Value = serde_json::from_str(s).unwrap_or(Value::Null);
    let kind = match v["kind"].as_f64().unwrap_or(0.0) {
        k if k < 0.5 => "flatten",
        k if k < 1.5 => "raise",
        _ => "clear",
    };
    format!("{kind}@{:.0},{:.0}r{:.0}", v["x"].as_f64().unwrap_or(0.0), v["z"].as_f64().unwrap_or(0.0), v["radius"].as_f64().unwrap_or(0.0))
}

#[derive(Clone, Debug)]
pub enum Payload {
    Entity(Box<Entity>),
    Json(Value),
}

impl Payload {
    fn to_json(&self) -> Value {
        match self {
            Payload::Entity(e) => serde_json::to_value(e).unwrap_or(Value::Null),
            Payload::Json(v) => v.clone(),
        }
    }
    fn bytes(&self) -> usize {
        match self {
            Payload::Entity(e) => std::mem::size_of::<Entity>() + json_len(e),
            Payload::Json(v) => 16 + json_len(v),
        }
    }
    /// (x, z) of the thing, for region checks.
    pub fn xz(&self) -> Option<[f32; 2]> {
        match self {
            Payload::Entity(e) => Some([e.position[0], e.position[2]]),
            Payload::Json(v) => Some([v.get("x")?.as_f64()? as f32, v.get("z")?.as_f64()? as f32]),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub key: Key,
    pub before: Option<Payload>,
    pub after: Option<Payload>,
}

impl Item {
    fn bytes(&self) -> usize {
        64 + self.before.as_ref().map_or(0, |p| p.bytes()) + self.after.as_ref().map_or(0, |p| p.bytes())
    }
    /// Positions this item touches (both sides), for region claims. Settings, scripts and sections have none.
    pub fn positions(&self) -> Vec<[f32; 2]> {
        if !matches!(self.key, Key::Entity(_) | Key::Stamp(_)) {
            return vec![];
        }
        self.before.iter().chain(self.after.iter()).filter_map(|p| p.xz()).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    /// Reverted by a later rollback_changes (the change seq that reverted it).
    Reverted(u64),
    /// Its workspace was merged: kept for undo but no longer rolled back with the workspace.
    Accepted,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub seq: u64,
    pub tool: String,
    pub params: Value,
    pub author: String,
    pub workspace: String,
    /// Unix time in seconds.
    pub time: f64,
    pub txn: u64,
    pub txn_name: String,
    pub items: Vec<Item>,
    pub bytes: usize,
    pub status: Status,
    /// rollback_changes: the changes this one reverted.
    pub reverts: Vec<u64>,
}

impl Change {
    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.items.iter().map(|i| &i.key)
    }

    /// Counts by kind: {entities: {added, changed, removed}, terrain: {added, removed}, scripts, settings, sections}.
    pub fn summary(&self) -> Value {
        let (mut ea, mut ec, mut er, mut ta, mut tr) = (0, 0, 0, 0, 0);
        let (mut scripts, mut settings, mut sections) = (vec![], vec![], vec![]);
        for i in &self.items {
            match &i.key {
                Key::Entity(_) => match (&i.before, &i.after) {
                    (None, Some(_)) => ea += 1,
                    (Some(_), None) => er += 1,
                    _ => ec += 1,
                },
                Key::Stamp(_) => {
                    if i.after.is_some() {
                        ta += 1
                    } else {
                        tr += 1
                    }
                }
                Key::Script(n) => scripts.push(n.clone()),
                Key::Setting(k) => settings.push(k.clone()),
                Key::Section(s) => sections.push(s.clone()),
            }
        }
        let mut m = Map::new();
        if ea + ec + er > 0 {
            m.insert("entities".into(), json!({"added": ea, "changed": ec, "removed": er}));
        }
        if ta + tr > 0 {
            m.insert("terrain".into(), json!({"added": ta, "removed": tr}));
        }
        if !scripts.is_empty() {
            m.insert("scripts".into(), json!(scripts));
        }
        if !settings.is_empty() {
            settings.truncate(20);
            m.insert("settings".into(), json!(settings));
        }
        if !sections.is_empty() {
            m.insert("sections".into(), json!(sections));
        }
        Value::Object(m)
    }

    pub fn to_json(&self, full: bool) -> Value {
        let mut v = json!({
            "seq": self.seq, "tool": self.tool, "author": self.author, "time": self.time,
            "status": match self.status { Status::Active => json!("active"), Status::Accepted => json!("accepted"), Status::Reverted(by) => json!(format!("reverted by {by}")) },
            "summary": self.summary(), "bytes": self.bytes,
        });
        if !self.workspace.is_empty() {
            v["workspace"] = json!(self.workspace);
        }
        if self.txn != 0 {
            v["transaction"] = json!(self.txn);
            v["transaction_name"] = json!(self.txn_name);
        }
        if !self.reverts.is_empty() {
            v["reverts"] = json!(self.reverts);
        }
        if full {
            v["params"] = self.params.clone();
            v["items"] = Value::Array(
                self.items
                    .iter()
                    .map(|i| json!({"key": i.key.label(), "before": i.before.as_ref().map(|p| p.to_json()), "after": i.after.as_ref().map(|p| p.to_json())}))
                    .collect(),
            );
        } else {
            let keys: Vec<String> = self.items.iter().take(12).map(|i| i.key.label()).collect();
            v["keys"] = json!(keys);
        }
        v
    }
}

/// How much of the world a call can change, so capture costs only what it must.
#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    /// Only adds entities (spawn_entity, spawn_light).
    Spawn,
    /// Only touches this entity.
    Entity(u32),
    /// Anything: entities, terrain, scripts, settings, and the named whole sections.
    Full { sections: Vec<&'static str> },
}

/// What was captured before a call.
pub enum Pre {
    /// The highest id there was (new entities get higher ones).
    Spawn(u32),
    Entity(u32, Option<Box<Entity>>),
    Full { stamps: Vec<Value>, scripts: Vec<(String, String)>, settings: Value, sections: Vec<(&'static str, Value)> },
}

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    pub max_changes: usize,
    pub max_bytes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { enabled: true, max_changes: 500, max_bytes: 256 << 20 }
    }
}

#[derive(Clone, Debug)]
pub struct Txn {
    pub id: u64,
    pub name: String,
    pub started: f64,
}

/// Who and why: recorded with each change.
#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub author: String,
    pub workspace: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Conflict {
    /// The thing both touched.
    pub key: String,
    /// The change being reverted.
    pub change: u64,
    /// The later change that also touched it, and who made it.
    pub later: u64,
    pub later_author: String,
}

#[derive(Default)]
pub struct Journal {
    pub cfg: Config,
    next_seq: u64,
    next_txn: u64,
    /// Applied changes, oldest first.
    pub changes: Vec<Change>,
    /// Undone steps (each a group of changes, oldest first inside), most recently undone last.
    pub undone: Vec<Vec<Change>>,
    /// id -> (fingerprint, copy) of every entity as the journal last saw it.
    shadow: IdMap<(u64, Entity)>,
    pub bytes: usize,
    pub evicted: u64,
    /// Open transaction per author.
    pub txns: HashMap<String, Txn>,
    pub workspaces: Vec<Workspace>,
    /// Nesting depth of tool calls: only the outermost call is journaled (batch is one change).
    pub depth: u32,
    /// Author and workspace of the outermost call that is running (for the editor tools themselves).
    pub call_meta: Meta,
}

/// Hasher for u32 ids (the std SipHash is several times slower and ids are not attacker-chosen).
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);
impl std::hash::Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0.rotate_left(5) ^ x as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}
type IdBuild = std::hash::BuildHasherDefault<IdHasher>;
type IdMap<V> = HashMap<u32, V, IdBuild>;
type IdSet = HashSet<u32, IdBuild>;

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn stamp_key(v: &Value) -> String {
    v.to_string()
}

/// The terrain edits while changes are applied: the last one with a given JSON is found without a search.
struct StampList {
    list: Vec<Option<Value>>,
    by_key: HashMap<String, Vec<usize>>,
}

impl StampList {
    fn new(list: Vec<Value>) -> Self {
        let mut s = StampList { list: vec![], by_key: HashMap::new() };
        list.into_iter().for_each(|v| s.push(v));
        s
    }
    fn push(&mut self, v: Value) {
        self.by_key.entry(stamp_key(&v)).or_default().push(self.list.len());
        self.list.push(Some(v));
    }
    fn remove(&mut self, key: &str) {
        if let Some(i) = self.by_key.get_mut(key).and_then(|l| l.pop()) {
            self.list[i] = None;
        }
    }
    fn into_list(self) -> Vec<Value> {
        self.list.into_iter().flatten().collect()
    }
}

/// Add what happened in the world store to the changes seen in the live list. An entity that only moved between
/// the two is no change; ids up to `known` were live before (when the live diff does not list their past).
fn merge_stored<D: Doc + ?Sized>(doc: &D, items: &mut Vec<Item>, mut before: HashMap<u32, Option<Entity>>, known: u32) {
    let mut ask: HashSet<u32> = before.keys().copied().collect();
    ask.extend(items.iter().filter(|i| i.after.is_none()).filter_map(|i| if let Key::Entity(id) = i.key { Some(id) } else { None }));
    let mut now: HashMap<u32, Entity> = doc.stored(&ask).into_iter().map(|e| (e.id, e)).collect();
    let boxed = |e: Entity| Payload::Entity(Box::new(e));
    items.retain_mut(|i| {
        let Key::Entity(id) = i.key else { return true };
        let was = before.remove(&id);
        let is = now.remove(&id);
        if i.before.is_none() {
            i.before = was.flatten().map(boxed);
        }
        if i.after.is_none() {
            i.after = is.map(boxed);
        }
        match (&i.before, &i.after) {
            (Some(Payload::Entity(a)), Some(Payload::Entity(b))) => fingerprint(&**a) != fingerprint(&**b),
            (None, None) => false,
            _ => true,
        }
    });
    let mut rest: Vec<(u32, Option<Entity>)> = before.into_iter().filter(|(id, _)| *id > known).collect();
    rest.sort_unstable_by_key(|r| r.0);
    for (id, was) in rest {
        let is = now.remove(&id);
        let same = match (&was, &is) {
            (Some(a), Some(b)) => fingerprint(a) == fingerprint(b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            items.push(Item { key: Key::Entity(id), before: was.map(boxed), after: is.map(boxed) });
        }
    }
}

impl Journal {
    pub fn last_seq(&self) -> u64 {
        self.next_seq
    }

    // ------------------------------------------------------------ capture

    /// Make the shadow equal to the world: copy only entities whose fingerprint moved.
    fn refresh_shadow<D: Doc + ?Sized>(&mut self, doc: &D) {
        let mut seen = IdSet::with_capacity_and_hasher(self.shadow.len(), IdBuild::default());
        let shadow = &mut self.shadow;
        doc.visit_entities(&mut |e| {
            seen.insert(e.id);
            let h = fingerprint(e);
            match shadow.get(&e.id) {
                Some((sh, _)) if *sh == h => {}
                _ => {
                    shadow.insert(e.id, (h, e.clone()));
                }
            }
        });
        if seen.len() != shadow.len() {
            shadow.retain(|id, _| seen.contains(id));
        }
    }

    pub fn pre<D: Doc + ?Sized>(&mut self, doc: &D, scope: &Scope) -> Pre {
        match scope {
            Scope::Spawn => {
                let mut top = 0;
                doc.visit_entities(&mut |e| top = top.max(e.id));
                Pre::Spawn(top)
            }
            Scope::Entity(id) => Pre::Entity(*id, doc.entity(*id).map(Box::new)),
            Scope::Full { sections } => {
                self.refresh_shadow(doc);
                Pre::Full { stamps: doc.stamps(), scripts: doc.scripts(), settings: doc.settings(), sections: sections.iter().map(|s| (*s, doc.section(s))).collect() }
            }
        }
    }

    /// What changed since `pre`. `stored`: what happened meanwhile to entities the world store keeps, as they were
    /// there before (None: not there); see `Store::track_start`.
    pub fn post<D: Doc + ?Sized>(&mut self, doc: &D, pre: Pre, stored: HashMap<u32, Option<Entity>>) -> Vec<Item> {
        // (ids up to this were there before, and the live differences do not list their past)
        let known = match &pre {
            Pre::Spawn(top) => Some(*top),
            Pre::Entity(..) => None,
            Pre::Full { .. } => Some(0),
        };
        let mut items = self.post_live(doc, pre);
        if let Some(known) = known
            && !stored.is_empty() {
                merge_stored(doc, &mut items, stored, known);
            }
        items
    }

    fn post_live<D: Doc + ?Sized>(&mut self, doc: &D, pre: Pre) -> Vec<Item> {
        let mut items = vec![];
        match pre {
            Pre::Spawn(top) => {
                doc.visit_entities(&mut |e| {
                    if e.id > top {
                        items.push(Item { key: Key::Entity(e.id), before: None, after: Some(Payload::Entity(Box::new(e.clone()))) });
                    }
                });
            }
            Pre::Entity(id, before) => {
                let after = doc.entity(id);
                let same = match (&before, &after) {
                    (Some(a), Some(b)) => fingerprint(&**a) == fingerprint(b),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    items.push(Item { key: Key::Entity(id), before: before.map(Payload::Entity), after: after.map(|e| Payload::Entity(Box::new(e))) });
                }
            }
            Pre::Full { stamps, scripts, settings, sections } => {
                // entities
                let mut seen = IdSet::with_capacity_and_hasher(self.shadow.len(), IdBuild::default());
                let shadow = &mut self.shadow;
                doc.visit_entities(&mut |e| {
                    seen.insert(e.id);
                    let h = fingerprint(e);
                    match shadow.get(&e.id) {
                        Some((sh, _)) if *sh == h => {}
                        old => {
                            let before = old.map(|(_, b)| Payload::Entity(Box::new(b.clone())));
                            items.push(Item { key: Key::Entity(e.id), before, after: Some(Payload::Entity(Box::new(e.clone()))) });
                            shadow.insert(e.id, (h, e.clone()));
                        }
                    }
                });
                if seen.len() != shadow.len() {
                    let mut gone: Vec<u32> = shadow.keys().filter(|id| !seen.contains(id)).copied().collect();
                    gone.sort_unstable();
                    for id in gone {
                        let (_, b) = shadow.remove(&id).unwrap();
                        items.push(Item { key: Key::Entity(id), before: Some(Payload::Entity(Box::new(b))), after: None });
                    }
                }
                // terrain edits, as a multiset
                let after = doc.stamps();
                let mut count: BTreeMap<String, (i64, Value)> = BTreeMap::new();
                for s in &stamps {
                    count.entry(stamp_key(s)).or_insert((0, s.clone())).0 -= 1;
                }
                for s in &after {
                    count.entry(stamp_key(s)).or_insert((0, s.clone())).0 += 1;
                }
                for (k, (n, v)) in count {
                    for _ in 0..n.unsigned_abs() {
                        let p = Some(Payload::Json(v.clone()));
                        items.push(if n > 0 { Item { key: Key::Stamp(k.clone()), before: None, after: p } } else { Item { key: Key::Stamp(k.clone()), before: p, after: None } });
                    }
                }
                // scripts
                let before: BTreeMap<String, String> = scripts.into_iter().collect();
                let now: BTreeMap<String, String> = doc.scripts().into_iter().collect();
                let names: std::collections::BTreeSet<&String> = before.keys().chain(now.keys()).collect();
                for n in names {
                    let (b, a) = (before.get(n), now.get(n));
                    if b != a {
                        items.push(Item { key: Key::Script(n.clone()), before: b.map(|s| Payload::Json(json!(s))), after: a.map(|s| Payload::Json(json!(s))) });
                    }
                }
                // settings, key by key
                let now = doc.settings();
                if let (Some(b), Some(a)) = (settings.as_object(), now.as_object()) {
                    for (k, av) in a {
                        let bv = b.get(k);
                        if bv != Some(av) {
                            items.push(Item { key: Key::Setting(k.clone()), before: bv.map(|v| Payload::Json(v.clone())), after: Some(Payload::Json(av.clone())) });
                        }
                    }
                }
                for (name, b) in sections {
                    let a = doc.section(name);
                    if name == "plans" {
                        let none = Map::new();
                        let (b, a) = (b.as_object().unwrap_or(&none), a.as_object().unwrap_or(&none));
                        let keys: std::collections::BTreeSet<&String> = b.keys().chain(a.keys()).collect();
                        for k in keys.into_iter().filter(|k| b.get(*k) != a.get(*k)) {
                            let side = |m: &Map<String, Value>| Some(Payload::Json(m.get(k).cloned().unwrap_or(Value::Null)));
                            items.push(Item { key: Key::Section(k.clone()), before: side(b), after: side(a) });
                        }
                        continue;
                    }
                    if a != b {
                        items.push(Item { key: Key::Section(name.to_string()), before: Some(Payload::Json(b)), after: Some(Payload::Json(a)) });
                    }
                }
            }
        }
        items
    }

    // ------------------------------------------------------------ applying

    /// Write one side of these items into the world, in order (`undo` = the before side, walked backwards).
    pub fn apply<D: Doc + ?Sized>(doc: &mut D, items: &[&Item], undo: bool) -> Result<(), String> {
        let mut stamps: Option<StampList> = None;
        let mut settings = Map::new();
        // (by id, in the order first met: a town is tens of thousands of these)
        let mut put: Vec<Option<Entity>> = vec![];
        let mut at: HashMap<u32, usize> = HashMap::new();
        let mut remove: HashSet<u32> = HashSet::new();
        let seq: Box<dyn Iterator<Item = &&Item>> = if undo { Box::new(items.iter().rev()) } else { Box::new(items.iter()) };
        for it in seq {
            let target = if undo { &it.before } else { &it.after };
            match &it.key {
                Key::Entity(id) => match target {
                    Some(Payload::Entity(e)) => {
                        remove.remove(id);
                        let i = *at.entry(*id).or_insert_with(|| {
                            put.push(None);
                            put.len() - 1
                        });
                        put[i] = Some((**e).clone());
                    }
                    _ => {
                        if let Some(i) = at.get(id) {
                            put[*i] = None;
                        }
                        remove.insert(*id);
                    }
                },
                Key::Stamp(k) => {
                    let st = stamps.get_or_insert_with(|| StampList::new(doc.stamps()));
                    // the side we go to has it: add one; it does not: remove one
                    match target {
                        Some(Payload::Json(v)) => st.push(v.clone()),
                        _ => st.remove(k),
                    }
                }
                Key::Script(n) => {
                    let src = match target {
                        Some(Payload::Json(v)) => v.as_str().map(String::from),
                        _ => None,
                    };
                    doc.set_script(n, src.as_deref());
                }
                Key::Setting(k) => {
                    if let Some(Payload::Json(v)) = target {
                        settings.insert(k.clone(), v.clone());
                    }
                }
                Key::Section(s) => {
                    if let Some(Payload::Json(v)) = target {
                        doc.set_section(s, v)?;
                    }
                }
            }
        }
        if !remove.is_empty() {
            doc.remove_entities(&remove);
        }
        let put: Vec<Entity> = put.into_iter().flatten().collect();
        if !put.is_empty() {
            doc.put_entities(put);
        }
        if let Some(st) = stamps {
            doc.set_stamps(st.into_list())?;
        }
        if !settings.is_empty() {
            doc.set_settings(&settings)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ recording

    pub fn open_txn(&self, author: &str) -> Option<&Txn> {
        self.txns.get(author)
    }

    /// Record a change (nothing if `items` is empty). Clears the redo stack. Returns its seq.
    pub fn record(&mut self, tool: &str, params: &Value, meta: &Meta, items: Vec<Item>) -> Option<u64> {
        if items.is_empty() {
            return None;
        }
        self.next_seq += 1;
        let seq = self.next_seq;
        let (txn, txn_name) = self.open_txn(&meta.author).map(|t| (t.id, t.name.clone())).unwrap_or((0, String::new()));
        // keep big parameter lists (a 5000-call batch) out of memory
        let plen = json_len(params);
        let params = if plen > 4096 { json!({"_truncated": true, "bytes": plen}) } else { params.clone() };
        let bytes = 256 + plen.min(4096) + items.iter().map(|i| i.bytes()).sum::<usize>();
        let c = Change { seq, tool: tool.into(), params, author: meta.author.clone(), workspace: meta.workspace.clone(), time: now(), txn, txn_name, items, bytes, status: Status::Active, reverts: vec![] };
        self.bytes += bytes;
        self.changes.push(c);
        for g in std::mem::take(&mut self.undone) {
            self.bytes -= g.iter().map(|c| c.bytes).sum::<usize>();
        }
        self.enforce_cap();
        Some(seq)
    }

    /// Drop the oldest changes until the journal is within its limits (the newest change always stays).
    pub fn enforce_cap(&mut self) {
        let count = |j: &Journal| j.changes.len() + j.undone.iter().map(|g| g.len()).sum::<usize>();
        while (count(self) > self.cfg.max_changes || self.bytes > self.cfg.max_bytes) && count(self) > 1 {
            if self.changes.len() > 1 || (self.changes.len() == 1 && !self.undone.is_empty()) {
                let c = self.changes.remove(0);
                self.bytes -= c.bytes;
            } else if !self.undone.is_empty() {
                let g = self.undone.remove(0);
                self.bytes -= g.iter().map(|c| c.bytes).sum::<usize>();
            } else {
                break;
            }
            self.evicted += 1;
        }
    }

    pub fn clear(&mut self) {
        self.changes.clear();
        self.undone.clear();
        self.bytes = 0;
        self.shadow.clear();
    }

    // ------------------------------------------------------------ conflicts

    /// Things that changes in `sel` touched and that a later change outside `sel` (not reverted) touched too.
    pub fn conflicts(&self, sel: &HashSet<u64>) -> Vec<Conflict> {
        let mut out = vec![];
        let first = match self.changes.iter().filter(|c| sel.contains(&c.seq)).map(|c| c.seq).min() {
            Some(s) => s,
            None => return out,
        };
        let later: Vec<&Change> = self.changes.iter().filter(|c| c.seq > first && !sel.contains(&c.seq) && !matches!(c.status, Status::Reverted(_))).collect();
        if later.is_empty() {
            return out;
        }
        let mut reported = HashSet::new();
        for c in self.changes.iter().filter(|c| sel.contains(&c.seq)) {
            let keys: HashSet<&Key> = c.keys().collect();
            for l in later.iter().filter(|l| l.seq > c.seq) {
                for k in l.keys() {
                    if keys.contains(k) && reported.insert(k.clone()) {
                        out.push(Conflict { key: k.label(), change: c.seq, later: l.seq, later_author: l.author.clone() });
                    }
                }
            }
        }
        out
    }

    fn conflict_keys(&self, sel: &HashSet<u64>) -> HashSet<Key> {
        let first = self.changes.iter().filter(|c| sel.contains(&c.seq)).map(|c| c.seq).min().unwrap_or(u64::MAX);
        let mut out = HashSet::new();
        for c in self.changes.iter().filter(|c| sel.contains(&c.seq)) {
            let keys: HashSet<&Key> = c.keys().collect();
            for l in self.changes.iter().filter(|l| l.seq > c.seq && l.seq > first && !sel.contains(&l.seq) && !matches!(l.status, Status::Reverted(_))) {
                for k in l.keys() {
                    if keys.contains(k) {
                        out.insert(k.clone());
                    }
                }
            }
        }
        out
    }

    // ------------------------------------------------------------ undo and redo

    /// The last undoable step: the newest change, or with `author` that author's newest, together with the
    /// rest of its transaction.
    fn last_step(&self, author: Option<&str>) -> Option<HashSet<u64>> {
        let last = self.changes.iter().rev().find(|c| !matches!(c.status, Status::Reverted(_)) && author.is_none_or(|a| c.author == a))?;
        if last.txn == 0 {
            return Some(HashSet::from([last.seq]));
        }
        Some(self.changes.iter().filter(|c| c.txn == last.txn).map(|c| c.seq).collect())
    }

    /// Undo `steps` steps. Refuses (changing nothing) when a later change by someone else touched the same
    /// things, unless `force`.
    pub fn undo<D: Doc + ?Sized>(&mut self, doc: &mut D, steps: usize, author: Option<&str>, force: bool) -> Result<Value, String> {
        let mut done = vec![];
        for _ in 0..steps {
            let Some(sel) = self.last_step(author) else { break };
            let conflicts = self.conflicts(&sel);
            if !conflicts.is_empty() && !force {
                if done.is_empty() {
                    return Err(format!(
                        "undo: later changes by others touched the same things: {}. Pass force: true to undo anyway (their edits to those things are lost), or undo without 'author'.",
                        serde_json::to_string(&conflicts).unwrap_or_default()
                    ));
                }
                break;
            }
            let group: Vec<Change> = {
                let mut g = vec![];
                let mut i = 0;
                while i < self.changes.len() {
                    if sel.contains(&self.changes[i].seq) {
                        g.push(self.changes.remove(i));
                    } else {
                        i += 1;
                    }
                }
                g
            };
            let items: Vec<&Item> = group.iter().flat_map(|c| c.items.iter()).collect();
            Self::apply(doc, &items, true)?;
            // undoing a rollback brings back what it had reverted
            for c in &group {
                for r in &c.reverts {
                    if let Some(x) = self.changes.iter_mut().find(|x| x.seq == *r) {
                        x.status = Status::Active;
                    }
                }
            }
            done.extend(group.iter().map(|c| json!({"seq": c.seq, "tool": c.tool, "author": c.author})));
            self.undone.push(group);
        }
        if done.is_empty() {
            return Err(match author {
                Some(a) => format!("undo: nothing to undo by '{a}'"),
                None => "undo: nothing to undo".into(),
            });
        }
        Ok(json!({"undone": done, "can_undo": self.changes.len(), "can_redo": self.undone.len()}))
    }

    pub fn redo<D: Doc + ?Sized>(&mut self, doc: &mut D, steps: usize) -> Result<Value, String> {
        let mut done = vec![];
        for _ in 0..steps {
            let Some(group) = self.undone.pop() else { break };
            let items: Vec<&Item> = group.iter().flat_map(|c| c.items.iter()).collect();
            Self::apply(doc, &items, false)?;
            for c in &group {
                for r in &c.reverts {
                    if let Some(x) = self.changes.iter_mut().find(|x| x.seq == *r) {
                        x.status = Status::Reverted(c.seq);
                    }
                }
            }
            done.extend(group.iter().map(|c| json!({"seq": c.seq, "tool": c.tool, "author": c.author})));
            for c in group {
                let at = self.changes.partition_point(|x| x.seq < c.seq);
                self.changes.insert(at, c);
            }
        }
        if done.is_empty() {
            return Err("redo: nothing to redo".into());
        }
        Ok(json!({"redone": done, "can_undo": self.changes.len(), "can_redo": self.undone.len()}))
    }

    // ------------------------------------------------------------ selective revert

    /// Revert the selected changes out of order, in place (no change is recorded here: the caller wraps
    /// this in a capture so the rollback is itself a change that can be undone).
    /// `partial`: skip the things that conflict and revert the rest. Returns (reverted seqs, conflicts, skipped keys).
    pub fn revert<D: Doc + ?Sized>(&mut self, doc: &mut D, sel: &HashSet<u64>, force: bool, partial: bool) -> Result<(Vec<u64>, Vec<Conflict>), String> {
        let conflicts = self.conflicts(sel);
        if !conflicts.is_empty() && !force && !partial {
            return Ok((vec![], conflicts));
        }
        let skip = if !force && partial { self.conflict_keys(sel) } else { HashSet::new() };
        let chosen: Vec<&Change> = self.changes.iter().filter(|c| sel.contains(&c.seq)).collect();
        let items: Vec<&Item> = chosen.iter().flat_map(|c| c.items.iter()).filter(|i| !skip.contains(&i.key)).collect();
        Self::apply(doc, &items, true)?;
        let seqs: Vec<u64> = chosen.iter().map(|c| c.seq).collect();
        Ok((seqs, conflicts))
    }

    pub fn mark_reverted(&mut self, seqs: &[u64], by: u64) {
        for c in self.changes.iter_mut().filter(|c| seqs.contains(&c.seq)) {
            c.status = Status::Reverted(by);
        }
        if let Some(c) = self.changes.iter_mut().find(|c| c.seq == by) {
            c.reverts = seqs.to_vec();
        }
    }

    /// Changes that match a rollback filter (only active ones).
    pub fn select(&self, author: Option<&str>, workspace: Option<&str>, txn: Option<u64>, since: Option<u64>) -> HashSet<u64> {
        self.changes
            .iter()
            .filter(|c| c.status == Status::Active)
            .filter(|c| author.is_none_or(|a| c.author == a))
            .filter(|c| workspace.is_none_or(|w| c.workspace == w))
            .filter(|c| txn.is_none_or(|t| c.txn == t))
            .filter(|c| since.is_none_or(|s| c.seq >= s))
            .map(|c| c.seq)
            .collect()
    }

    // ------------------------------------------------------------ transactions

    pub fn begin(&mut self, author: &str, name: &str) -> Result<Value, String> {
        if let Some(t) = self.txns.get(author) {
            return Err(format!("begin_transaction: '{author}' already has transaction {} '{}' open. Commit or abort it first.", t.id, t.name));
        }
        self.next_txn += 1;
        let t = Txn { id: self.next_txn, name: name.to_string(), started: now() };
        let v = json!({"transaction": t.id, "name": t.name, "author": author});
        self.txns.insert(author.to_string(), t);
        Ok(v)
    }

    pub fn commit(&mut self, author: &str) -> Result<Value, String> {
        let t = self.txns.remove(author).ok_or_else(|| format!("commit_transaction: '{author}' has no open transaction (begin_transaction first)"))?;
        let n = self.changes.iter().filter(|c| c.txn == t.id).count();
        Ok(json!({"transaction": t.id, "name": t.name, "changes": n, "note": "undo reverts the whole transaction as one step"}))
    }

    /// Revert everything the open transaction did and forget those changes.
    pub fn abort<D: Doc + ?Sized>(&mut self, doc: &mut D, author: &str, force: bool) -> Result<Value, String> {
        let t = self.txns.get(author).cloned().ok_or_else(|| format!("abort_transaction: '{author}' has no open transaction"))?;
        let sel: HashSet<u64> = self.changes.iter().filter(|c| c.txn == t.id && !matches!(c.status, Status::Reverted(_))).map(|c| c.seq).collect();
        let (seqs, conflicts) = self.revert(doc, &sel, force, false)?;
        if !conflicts.is_empty() && seqs.is_empty() && !sel.is_empty() {
            return Err(format!(
                "abort_transaction: later changes by others touched the same things: {}. Pass force: true to abort anyway.",
                serde_json::to_string(&conflicts).unwrap_or_default()
            ));
        }
        self.txns.remove(author);
        let before = self.changes.len();
        let mut freed = 0;
        self.changes.retain(|c| {
            let drop = c.txn == t.id;
            if drop {
                freed += c.bytes;
            }
            !drop
        });
        self.bytes -= freed;
        Ok(json!({"transaction": t.id, "name": t.name, "reverted": before - self.changes.len()}))
    }

    /// Changes that are in memory, newest first.
    pub fn history(&self, limit: usize, author: Option<&str>, workspace: Option<&str>) -> Vec<Value> {
        self.changes
            .iter()
            .rev()
            .filter(|c| author.is_none_or(|a| c.author == a) && workspace.is_none_or(|w| c.workspace == w))
            .take(limit)
            .map(|c| c.to_json(false))
            .collect()
    }

    pub fn find(&self, seq: u64) -> Option<&Change> {
        self.changes.iter().find(|c| c.seq == seq).or_else(|| self.undone.iter().flatten().find(|c| c.seq == seq))
    }
}
