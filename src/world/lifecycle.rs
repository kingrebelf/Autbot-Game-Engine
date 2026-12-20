//! Lifecycles: what happens to a thing over game days when nobody is looking.
//!
//! A damaged storefront is boarded up, then repaired; a wrecked car is towed; litter is swept up; a crop grows,
//! ripens and is harvested. An entity carries this as data (`Entity::lifecycle`): the state it is in, when it
//! entered it on the simulation clock (`since`, in days of the home planet), and rules `{from, to, after_days,
//! chance, set}`, given inline or by naming a preset from `rules/lifecycle.json` (games add their own presets in a
//! file of the same name; see `Library`).
//!
//! The state at any time is a pure function of (the lifecycle, the entity id, the time): `advance` walks the
//! rules from `since` and returns every transition due by `now`, each at the exact time its rule says, not when it
//! was noticed. So the answer is the same whether someone stood there watching (the live tick runs it every few
//! frames) or came back three days later (the cell is caught up as it loads, `world::on_cell_load`), and an
//! unloaded entity read by `get_entity` reports its up-to-date state without being touched. A rule's `chance` is
//! rolled once per entry into its `from` state, from a hash of (seed, id, the time of that entry, rule index), so
//! it is repeatable too. Nothing about a lifecycle needs saving beyond the entity itself.

use crate::scene::Entity;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// More transitions than this in one `advance` means rules that loop with no time between them.
const MAX_STEPS: usize = 256;

fn is_zero_u64(x: &u64) -> bool {
    *x == 0
}
fn one() -> f64 {
    1.0
}
fn is_one(x: &f64) -> bool {
    *x == 1.0
}

/// A lifecycle on an entity.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lifecycle {
    /// The state the entity is in ("intact", "damaged", "boarded"...).
    pub state: String,
    /// When it entered that state: simulated days (the engine's `day` plus `time_of_day / 24`).
    pub since: f64,
    /// A preset from rules/lifecycle.json; its rules and states are used where this lifecycle has none of its own.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preset: String,
    /// Rules of its own (replace the preset's).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// What entering a state changes, by state name (added to the preset's; these win).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, SetSpec>,
    /// Mixed into the chance rolls, so two lifecycles with the same rules can go different ways.
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub seed: u64,
    /// How the entity looked when the lifecycle was set: `set: {restore: true}` puts this back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<Look>,
}

/// One rule: in state `from` for `after_days`, the entity goes to `to` (if the roll against `chance` passes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub from: String,
    pub to: String,
    pub after_days: f64,
    /// 0 to 1, rolled once each time the entity enters `from`. When it fails, the next rule from the same state
    /// (by `after_days`) is tried; when every one fails, the entity stays.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub chance: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<SetSpec>,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { from: String::new(), to: String::new(), after_days: 0.0, chance: 1.0, set: None }
    }
}

/// What a transition changes on the entity.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissive: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    /// Scale as a multiple of the original scale (a crop growing).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_factor: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags_add: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags_remove: Vec<String>,
    /// Keys merged into the entity's `data` (null removes a key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    /// Put the original look back (colour, mesh, scale, emissive).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restore: bool,
    /// The entity is gone (towed away, swept up).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub remove: bool,
}

/// The visual fields a lifecycle may change and restore.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub color: [f32; 3],
    pub emissive: f32,
    pub mesh: String,
    pub scale: [f32; 3],
}

impl Look {
    pub fn of(e: &Entity) -> Look {
        Look { color: e.color, emissive: e.emissive, mesh: e.mesh.clone(), scale: e.scale }
    }
}

/// A named, reusable lifecycle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub about: String,
    /// The state a new lifecycle starts in.
    pub initial: String,
    /// The state `damage_entity` puts it in.
    pub damaged: String,
    pub rules: Vec<Rule>,
    pub states: BTreeMap<String, SetSpec>,
}

/// The presets: the built-in `rules/lifecycle.json`, then the same file in the working directory or next to the
/// executable (a game's own), whose presets are added to and replace built-in ones of the same name.
pub struct Library {
    pub presets: BTreeMap<String, Preset>,
}

const BUILTIN: &str = include_str!("../../rules/lifecycle.json");

fn parse_presets(text: &str) -> Result<BTreeMap<String, Preset>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let p = v.get("presets").cloned().unwrap_or(v);
    let mut map: BTreeMap<String, Preset> = BTreeMap::new();
    for (k, x) in p.as_object().ok_or("presets must be an object")? {
        if k.starts_with('_') {
            continue;
        }
        let pr: Preset = serde_json::from_value(x.clone()).map_err(|e| format!("preset {k}: {e}"))?;
        map.insert(k.clone(), pr);
    }
    Ok(map)
}

impl Library {
    pub fn builtin() -> Library {
        Library { presets: parse_presets(BUILTIN).unwrap_or_else(|e| panic!("rules/lifecycle.json: {e}")) }
    }

    pub fn get() -> &'static Library {
        static LIB: OnceLock<Library> = OnceLock::new();
        LIB.get_or_init(|| {
            let mut lib = Library::builtin();
            let mut paths = vec![std::path::PathBuf::from("rules/lifecycle.json")];
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent() {
                    paths.push(dir.join("rules/lifecycle.json"));
                }
            for p in paths {
                let Ok(s) = std::fs::read_to_string(&p) else { continue };
                if s.trim() == BUILTIN.trim() {
                    continue;
                }
                match parse_presets(&s) {
                    Ok(m) => lib.presets.extend(m),
                    Err(e) => log::warn!("lifecycle: {} ignored: {e}", p.display()),
                }
            }
            lib
        })
    }

    /// The rules in force for a lifecycle: its own, or its preset's.
    pub fn rules<'a>(&'a self, lc: &'a Lifecycle) -> &'a [Rule] {
        if !lc.rules.is_empty() {
            return &lc.rules;
        }
        self.presets.get(&lc.preset).map(|p| p.rules.as_slice()).unwrap_or(&[])
    }

    /// What entering `state` changes: the lifecycle's own entry, else the preset's.
    pub fn state_set<'a>(&'a self, lc: &'a Lifecycle, state: &str) -> Option<&'a SetSpec> {
        lc.states.get(state).or_else(|| self.presets.get(&lc.preset).and_then(|p| p.states.get(state)))
    }

    pub fn json(&self) -> Value {
        json!(self.presets)
    }
}

/// A transition: from, to, the simulated day it happened, and the rule's own changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub from: String,
    pub to: String,
    pub at: f64,
    pub rule: usize,
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The chance roll of rule `rule` for an entity that entered its state at `since`: 0 to 1. `since` is rounded to
/// a microday (0.09 s), so a time that went through a text round trip (the store, a save) rolls the same.
pub fn roll(seed: u64, id: u32, since: f64, rule: usize) -> f64 {
    let t = (since * 1.0e6).round() as i64 as u64;
    let h = mix(mix(mix(seed ^ 0x6c69_6665) ^ id as u64) ^ t) ^ rule as u64;
    (mix(h) >> 11) as f64 / (1u64 << 53) as f64
}

/// The next transition out of `state` entered at `since`: the rules from that state in order of `after_days`
/// (then as written), the first whose roll passes. None when no rule leads out or every roll failed.
pub fn next(rules: &[Rule], state: &str, since: f64, seed: u64, id: u32) -> Option<(usize, f64)> {
    let mut cand: Vec<(usize, &Rule)> = rules.iter().enumerate().filter(|(_, r)| r.from == state && r.to != state || r.from == "*" && r.to != state).collect();
    cand.sort_by(|a, b| a.1.after_days.total_cmp(&b.1.after_days).then(a.0.cmp(&b.0)));
    for (i, r) in cand {
        let c = if r.chance.is_finite() { r.chance } else { 1.0 };
        if c >= 1.0 || roll(seed, id, since, i) < c {
            return Some((i, since + r.after_days.max(0.0)));
        }
    }
    None
}

/// Every transition due by `now` (in order). Pure: the same lifecycle, id and time give the same answer.
pub fn advance(lc: &Lifecycle, id: u32, now: f64, lib: &Library) -> Vec<Step> {
    let rules = lib.rules(lc);
    let mut out = vec![];
    let (mut state, mut since) = (lc.state.clone(), lc.since);
    while out.len() < MAX_STEPS {
        let Some((i, at)) = next(rules, &state, since, lc.seed, id) else { break };
        if at > now {
            break;
        }
        let to = rules[i].to.clone();
        out.push(Step { from: std::mem::replace(&mut state, to.clone()), to, at, rule: i });
        since = at;
        if out.last().is_some_and(|s| rules[s.rule].set.as_ref().is_some_and(|x| x.remove) || lib.state_set(lc, &s.to).is_some_and(|x| x.remove)) {
            break;
        }
    }
    out
}

/// When the next transition is due (None: never, as things stand).
pub fn due(lc: &Lifecycle, id: u32, lib: &Library) -> Option<f64> {
    next(lib.rules(lc), &lc.state, lc.since, lc.seed, id).map(|(_, at)| at)
}

/// Apply one set of changes to an entity. Returns true when the entity is to be removed.
pub fn apply_set(ent: &mut Entity, s: &SetSpec, original: Option<&Look>) -> bool {
    if s.restore
        && let Some(o) = original {
            ent.color = o.color;
            ent.emissive = o.emissive;
            ent.mesh = o.mesh.clone();
            ent.scale = o.scale;
        }
    if let Some(c) = s.color {
        ent.color = c;
    }
    if let Some(x) = s.emissive {
        ent.emissive = x;
    }
    if let Some(m) = &s.mesh {
        ent.mesh = m.clone();
    }
    if let Some(sc) = s.scale {
        ent.scale = sc;
    }
    if let Some(f) = s.scale_factor {
        let base = original.map(|o| o.scale).unwrap_or(ent.scale);
        ent.scale = [base[0] * f[0], base[1] * f[1], base[2] * f[2]];
    }
    for t in &s.tags_remove {
        ent.tags.retain(|x| x != t);
    }
    for t in &s.tags_add {
        if !ent.tags.contains(t) {
            ent.tags.push(t.clone());
        }
    }
    if let Some(Value::Object(m)) = &s.data {
        if !ent.data.is_object() {
            ent.data = json!({});
        }
        if let Some(d) = ent.data.as_object_mut() {
            for (k, v) in m {
                if v.is_null() {
                    d.remove(k);
                } else {
                    d.insert(k.clone(), v.clone());
                }
            }
        }
    }
    ent.sanitize();
    s.remove
}

/// Put an entity into `state` now (set_lifecycle with a state, damage_entity): its `since` becomes `now` and the
/// state's own changes are applied. Returns true when the entity is to be removed.
pub fn enter(ent: &mut Entity, state: &str, now: f64, lib: &Library) -> bool {
    let Some(mut lc) = ent.lifecycle.take() else { return false };
    lc.state = state.to_string();
    lc.since = now;
    let set = lib.state_set(&lc, state).cloned();
    ent.lifecycle = Some(lc);
    let orig = ent.lifecycle.as_ref().and_then(|l| l.original.clone());
    set.is_some_and(|s| apply_set(ent, &s, orig.as_ref()))
}

/// Bring an entity's lifecycle up to `now`: apply every transition due, rule changes then the new state's.
/// Returns the transitions and whether the entity is to be removed.
pub fn update(ent: &mut Entity, now: f64, lib: &Library) -> (Vec<Step>, bool) {
    let Some(lc) = ent.lifecycle.as_ref() else { return (vec![], false) };
    let steps = advance(lc, ent.id, now, lib);
    if steps.is_empty() {
        return (steps, false);
    }
    let lc = ent.lifecycle.clone().unwrap();
    let rules = lib.rules(&lc).to_vec();
    let mut removed = false;
    for s in &steps {
        if let Some(set) = &rules[s.rule].set {
            removed |= apply_set(ent, set, lc.original.as_ref());
        }
        if let Some(set) = lib.state_set(&lc, &s.to) {
            removed |= apply_set(ent, set, lc.original.as_ref());
        }
    }
    let last = steps.last().unwrap();
    if let Some(l) = ent.lifecycle.as_mut() {
        l.state = last.to.clone();
        l.since = last.at;
    }
    (steps, removed)
}

/// What catching up a batch of entities did (a cell coming back).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CatchUp {
    pub changed: usize,
    pub removed: Vec<u32>,
    /// (id, from, to, at) of every transition, in order.
    pub transitions: Vec<(u32, String, String, f64)>,
}

/// Bring every entity of a batch up to `now`, dropping those whose lifecycle removed them.
pub fn catch_up(ents: &mut Vec<Entity>, now: f64, lib: &Library) -> CatchUp {
    let mut out = CatchUp::default();
    ents.retain_mut(|ent| {
        if ent.lifecycle.is_none() {
            return true;
        }
        let (steps, removed) = update(ent, now, lib);
        if !steps.is_empty() {
            out.changed += 1;
        }
        for s in steps {
            out.transitions.push((ent.id, s.from, s.to, s.at));
        }
        if removed {
            out.removed.push(ent.id);
        }
        !removed
    });
    out
}

/// Check a lifecycle before it goes on an entity: a known preset or rules, sane numbers.
pub fn validate(lc: &Lifecycle, lib: &Library) -> Result<(), String> {
    if lc.rules.is_empty() && !lib.presets.contains_key(&lc.preset) {
        return Err(if lc.preset.is_empty() {
            "a lifecycle needs a preset or rules".to_string()
        } else {
            format!("no lifecycle preset '{}' (presets: {})", lc.preset, lib.presets.keys().cloned().collect::<Vec<_>>().join(", "))
        });
    }
    for (i, r) in lc.rules.iter().enumerate() {
        if r.from.is_empty() || r.to.is_empty() {
            return Err(format!("rules[{i}]: from and to are required"));
        }
        if !r.after_days.is_finite() || r.after_days < 0.0 {
            return Err(format!("rules[{i}]: after_days must be a number of days, 0 or more"));
        }
        if !(0.0..=1.0).contains(&r.chance) {
            return Err(format!("rules[{i}]: chance must be between 0 and 1"));
        }
    }
    if !lc.since.is_finite() {
        return Err("since must be a number of days".into());
    }
    Ok(())
}

/// Meshes a lifecycle may switch to (checked before it is set: a bad name would only show days later).
pub fn meshes(lc: &Lifecycle, lib: &Library) -> Vec<String> {
    let mut out: Vec<String> = lib.rules(lc).iter().filter_map(|r| r.set.as_ref().and_then(|s| s.mesh.clone())).collect();
    out.extend(lc.states.values().filter_map(|s| s.mesh.clone()));
    if let Some(p) = lib.presets.get(&lc.preset) {
        out.extend(p.states.values().filter_map(|s| s.mesh.clone()));
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library {
        Library::builtin()
    }

    fn storefront(since: f64) -> Entity {
        let mut e = Entity { id: 7, color: [0.8, 0.2, 0.2], ..Default::default() };
        e.lifecycle = Some(Box::new(Lifecycle { state: "damaged".into(), since, preset: "storefront".into(), original: Some(Look::of(&e)), ..Default::default() }));
        e
    }

    #[test]
    fn builtin_presets_parse_and_validate() {
        let l = lib();
        for name in ["storefront", "vehicle_wreck", "litter", "debris", "crop"] {
            let p = l.presets.get(name).unwrap_or_else(|| panic!("preset {name}"));
            assert!(!p.rules.is_empty() && !p.initial.is_empty(), "{name}");
            validate(&Lifecycle { preset: name.into(), ..Default::default() }, &l).unwrap();
        }
        assert!(validate(&Lifecycle { preset: "nope".into(), ..Default::default() }, &l).unwrap_err().contains("storefront"));
        let bad = Lifecycle { rules: vec![Rule { from: "a".into(), to: "b".into(), after_days: -1.0, chance: 1.0, set: None }], ..Default::default() };
        assert!(validate(&bad, &l).is_err());
    }

    #[test]
    fn storefront_follows_its_rules() {
        let l = lib();
        // damaged at day 10: boarded half a day later, repairs start two days after that, done three days later
        let lc = storefront(10.0).lifecycle.unwrap();
        assert!(advance(&lc, 7, 10.4, &l).is_empty());
        let s = advance(&lc, 7, 10.5, &l);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].to.as_str(), s[0].at), ("boarded", 10.5));
        let s = advance(&lc, 7, 13.0, &l);
        assert_eq!(s.iter().map(|x| x.to.as_str()).collect::<Vec<_>>(), ["boarded", "repairing"]);
        assert_eq!(s[1].at, 12.5);
        let s = advance(&lc, 7, 100.0, &l);
        assert_eq!(s.last().unwrap().to, "intact");
        assert_eq!(s.last().unwrap().at, 15.5);
        // and the look: boarded is wood-coloured, intact gets its own colour back
        let mut e = storefront(10.0);
        update(&mut e, 11.0, &l);
        assert_eq!(e.lifecycle.as_ref().unwrap().state, "boarded");
        assert_ne!(e.color, [0.8, 0.2, 0.2]);
        assert!(e.tags.contains(&"boarded".to_string()));
        update(&mut e, 20.0, &l);
        assert_eq!(e.lifecycle.as_ref().unwrap().state, "intact");
        assert_eq!(e.lifecycle.as_ref().unwrap().since, 15.5);
        assert_eq!(e.color, [0.8, 0.2, 0.2]);
        assert!(!e.tags.iter().any(|t| t == "boarded" || t == "scaffolding"));
    }

    #[test]
    fn watching_equals_coming_back() {
        // rules with chances and branches, so the rolls matter
        let l = lib();
        let rules = vec![
            Rule { from: "a".into(), to: "b".into(), after_days: 0.3, chance: 0.5, set: Some(SetSpec { color: Some([0.1, 0.2, 0.3]), ..Default::default() }) },
            Rule { from: "a".into(), to: "c".into(), after_days: 0.7, chance: 1.0, set: None },
            Rule { from: "b".into(), to: "a".into(), after_days: 0.45, chance: 0.6, set: Some(SetSpec { tags_add: vec!["back".into()], ..Default::default() }) },
            Rule { from: "c".into(), to: "a".into(), after_days: 0.2, chance: 0.9, set: Some(SetSpec { scale_factor: Some([1.1, 1.0, 1.0]), ..Default::default() }) },
        ];
        for id in 1..40u32 {
            let mk = || {
                let mut e = Entity { id, ..Default::default() };
                e.lifecycle = Some(Box::new(Lifecycle { state: "a".into(), since: 3.25, rules: rules.clone(), seed: 11, original: Some(Look::of(&e)), ..Default::default() }));
                e
            };
            // watched: a tick every simulated minute for ten days (through a store round trip now and then)
            let mut w = mk();
            let mut t = 3.25;
            let mut n = 0;
            while t < 13.25 {
                t += 1.0 / 1440.0;
                n += 1;
                update(&mut w, t, &l);
                if n % 997 == 0 {
                    w = crate::world::store::decode(&crate::world::store::encode(&[w])).unwrap().remove(0);
                }
            }
            // came back once, ten days later
            let mut c = mk();
            let (steps, _) = update(&mut c, t, &l);
            // (a store round trip may move a time by the last bit, as serde_json reads numbers: compare to a microsecond)
            let (lw, lc) = (w.lifecycle.take().unwrap(), c.lifecycle.take().unwrap());
            assert!((lw.since - lc.since).abs() < 1e-9, "id {id}: {} vs {}", lw.since, lc.since);
            assert_eq!(Lifecycle { since: 0.0, ..*lw }, Lifecycle { since: 0.0, ..*lc }, "id {id}");
            assert_eq!(serde_json::to_value(&w).unwrap(), serde_json::to_value(&c).unwrap(), "id {id} after {} steps", steps.len());
        }
    }

    #[test]
    fn deterministic_and_chance_is_honoured() {
        let l = lib();
        let rules = vec![Rule { from: "a".into(), to: "b".into(), after_days: 1.0, chance: 0.3, set: None }];
        let lc = Lifecycle { state: "a".into(), since: 0.0, rules: rules.clone(), ..Default::default() };
        // the same inputs, the same answer
        for id in 0..50 {
            assert_eq!(advance(&lc, id, 5.0, &l), advance(&lc, id, 5.0, &l));
        }
        // about 30% of entities go
        let n = (0..10_000u32).filter(|id| !advance(&lc, *id, 5.0, &l).is_empty()).count();
        assert!((2700..3300).contains(&n), "{n}");
        // a different seed sends different ones
        let lc2 = Lifecycle { seed: 5, ..lc.clone() };
        let differ = (0..1000u32).filter(|id| advance(&lc, *id, 5.0, &l).is_empty() != advance(&lc2, *id, 5.0, &l).is_empty()).count();
        assert!(differ > 200, "{differ}");
        // chance 0 never fires, 1 always
        let never = Lifecycle { rules: vec![Rule { chance: 0.0, ..rules[0].clone() }], ..lc.clone() };
        assert!((0..500).all(|id| advance(&never, id, 99.0, &l).is_empty()));
        // a roll survives a text round trip of since
        let s = 2.0 + 1.0 / 3.0;
        let back: f64 = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(roll(1, 2, s, 0), roll(1, 2, back, 0));
    }

    #[test]
    fn loops_without_time_stop_and_removal_ends() {
        let l = lib();
        let lc = Lifecycle { state: "a".into(), rules: vec![Rule { from: "a".into(), to: "b".into(), ..Default::default() }, Rule { from: "b".into(), to: "a".into(), ..Default::default() }], ..Default::default() };
        assert_eq!(advance(&lc, 1, 1.0, &l).len(), MAX_STEPS);
        // litter is swept up (removed) and nothing follows
        let mut ents: Vec<Entity> = (1..=200).map(|id| Entity { id, lifecycle: Some(Box::new(Lifecycle { state: "present".into(), preset: "litter".into(), ..Default::default() })), ..Default::default() }).collect();
        ents.push(Entity { id: 999, ..Default::default() });
        let r = catch_up(&mut ents, 30.0, &l);
        assert_eq!(r.removed.len(), 200, "all litter is gone within a month");
        assert_eq!(ents.len(), 1);
        assert_eq!(ents[0].id, 999);
    }

    #[test]
    fn enter_applies_the_state() {
        let l = lib();
        let mut e = storefront(0.0);
        e.lifecycle.as_mut().unwrap().state = "intact".into();
        enter(&mut e, "damaged", 4.0, &l);
        let lc = e.lifecycle.as_ref().unwrap();
        assert_eq!((lc.state.as_str(), lc.since), ("damaged", 4.0));
        assert!(e.tags.contains(&"damaged".to_string()));
        assert_eq!(due(lc, e.id, &l), Some(4.5));
    }

    #[test]
    fn lifecycle_survives_saves() {
        let e = storefront(2.5);
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["lifecycle"]["preset"], "storefront");
        assert_eq!(v["lifecycle"]["since"], 2.5);
        let back: Entity = serde_json::from_value(v).unwrap();
        assert_eq!(back.lifecycle, e.lifecycle);
        // entities without one write nothing
        assert!(serde_json::to_value(Entity::default()).unwrap().get("lifecycle").is_none());
    }
}
