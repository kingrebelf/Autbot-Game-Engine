//! Interactions: contextual actions the player triggers near something (open a door, pick up a
//! bag, talk to a vendor, sit, get in a car). Each is plain data:
//!
//! ```json
//! {"interactions": [
//!   {"id": "back_door", "prompt": "{interact} Open the door", "position": [12, 0, -4], "kind": "door",
//!    "radius": 2, "facing": 60, "hold": 0.5, "once": true,
//!    "requires": {"item": "keycard"},
//!    "actions": [{"do": "set", "var": "door_open", "value": true}, {"do": "sound", "name": "door_open"}]},
//!   {"id": "talk_ruth", "prompt": "{talk} Talk to Ruth", "actor": "ruth", "action": "talk", "kind": "talk",
//!    "actions": [{"do": "start_mission", "mission": "meet_contact"}]},
//!   {"id": "atm", "prompt": "{interact} Use the ATM", "entity": 4012, "cooldown": 5, "kind": "use",
//!    "actions": [{"do": "money", "amount": 20}]}
//! ]}
//! ```
//!
//! Where it is: exactly one of `position` [x, y, z], `entity` (an entity id that is in
//! `view.actors`) or `actor` (a tag: follows the nearest actor with it). The player must be within
//! `radius` metres (default 2, horizontal; at most 3 m above or below) and look within `facing`
//! degrees of it (default 60; 0 turns the check off). The player triggers it with the input action
//! `action` (default `interact`): a press (rising edge), or held for `hold` seconds. `cooldown`
//! seconds must pass between uses; `once` makes it single-use; `requires` is a condition.
//! `kind` (door, pickup, talk, buy, sit, enter_vehicle, use...) is a hint for animations and UI.
//!
//! Each frame the single best candidate (closest, then best aligned) gets the focus: `focus()`
//! returns its id, prompt (with button tokens like `{interact}` for the glue to replace) and hold
//! progress 0..1.
//!
//! Which tick to call: [`interact_tick`] (a free function with the whole `Gameplay`) evaluates
//! `requires` and runs the actions of the interactions used; prefer it. [`Interactions::tick`]
//! ignores `requires` (the framework's older call); its fired actions come from `take_fired`.
//!
//! Events: `interaction_focused` {id, prompt, kind}, `interaction_unfocused` {id},
//! `interacted` {id, kind, by}.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn two() -> f64 {
    2.0
}
fn sixty() -> f64 {
    60.0
}
fn interact_name() -> String {
    "interact".into()
}
fn default_prompt() -> String {
    "{interact} Use".into()
}
fn use_kind() -> String {
    "use".into()
}

/// Vertical distance (m) beyond which an interaction is out of reach.
const MAX_DY: f64 = 3.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionDef {
    pub id: String,
    #[serde(default = "default_prompt")]
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default = "two")]
    pub radius: f64,
    /// Degrees the player's view may be off from the interaction (0 = no check).
    #[serde(default = "sixty")]
    pub facing: f64,
    /// Input action that triggers it.
    #[serde(default = "interact_name")]
    pub action: String,
    /// Seconds to hold (0 = a press).
    #[serde(default)]
    pub hold: f64,
    #[serde(default)]
    pub cooldown: f64,
    #[serde(default)]
    pub once: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default = "use_kind")]
    pub kind: String,
}

impl InteractionDef {
    /// Where it is: a point, or the tag of the actor that offers it.
    pub fn place(&self) -> (Option<[f64; 3]>, Option<&str>) {
        (self.position, self.actor.as_deref())
    }

    pub fn parse(v: &Value) -> Result<InteractionDef, String> {
        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("?").to_string();
        let d: InteractionDef = serde_json::from_value(v.clone()).map_err(|e| format!("interaction '{id}': {e}"))?;
        check_id("interaction", &d.id)?;
        let anchors = d.position.is_some() as u8 + d.entity.is_some() as u8 + d.actor.is_some() as u8;
        if anchors != 1 {
            return Err(format!("interaction '{}': needs exactly one of position [x, y, z], entity (an entity id) or actor (a tag)", d.id));
        }
        if !(d.radius > 0.0 && d.radius <= 100.0) {
            return Err(format!("interaction '{}': radius must be above 0 and at most 100 metres", d.id));
        }
        if d.hold < 0.0 || d.cooldown < 0.0 || d.facing < 0.0 {
            return Err(format!("interaction '{}': hold, cooldown and facing cannot be negative", d.id));
        }
        if d.action.is_empty() {
            return Err(format!("interaction '{}': action must name an input action", d.id));
        }
        Ok(d)
    }

    /// Where it is this frame (None when its entity or actor is not in view).
    pub fn world_pos(&self, view: &WorldView) -> Option<[f64; 3]> {
        if let Some(p) = self.position {
            return Some(p);
        }
        if let Some(e) = self.entity {
            return view.actors.iter().find(|a| a.id == e).map(|a| a.pos);
        }
        let tag = self.actor.as_deref()?;
        let mut best: Option<(f64, [f64; 3])> = None;
        for a in view.actors.iter().filter(|a| a.has_tag(tag)) {
            let d = dist2d(a.pos, view.player_pos);
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, a.pos));
            }
        }
        best.map(|(_, p)| p)
    }
}

/// Every interaction and its use state.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Interactions {
    pub defs: BTreeMap<String, InteractionDef>,
    /// Times each was used.
    pub used: BTreeMap<String, u32>,
    /// Clock time each is available again.
    pub ready_at: BTreeMap<String, f64>,
    /// Own clock (seconds of ticks), for cooldowns.
    pub clock: f64,
    #[serde(skip)]
    fired: Vec<(String, Vec<Action>)>,
    #[serde(skip)]
    focus: Option<String>,
    #[serde(skip)]
    hold: f64,
    /// Waiting for the button to be released after a held trigger.
    #[serde(skip)]
    latched: bool,
    #[serde(skip)]
    last_actions: Vec<String>,
}

/// Why an interaction is not usable now (None = usable).
fn blocked(i: &Interactions, d: &InteractionDef, disabled: &BTreeSet<String>) -> Option<&'static str> {
    if disabled.contains(&d.id) {
        return Some("disabled");
    }
    if d.once && i.used.get(&d.id).copied().unwrap_or(0) > 0 {
        return Some("used");
    }
    if i.ready_at.get(&d.id).is_some_and(|t| *t > i.clock) {
        return Some("cooldown");
    }
    None
}

/// Angle in degrees between where the player looks and the point.
fn look_angle(view: &WorldView, p: [f64; 3]) -> f64 {
    let dx = p[0] - view.player_pos[0];
    let dz = p[2] - view.player_pos[2];
    let l = (dx * dx + dz * dz).sqrt();
    if l < 1e-6 {
        return 0.0;
    }
    let r = view.player_yaw.to_radians();
    let c = ((r.sin() * dx - r.cos() * dz) / l).clamp(-1.0, 1.0);
    c.acos().to_degrees()
}

impl Interactions {
    /// Load interactions (a list with ids or an object keyed by id); same ids replace old ones.
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let list: Vec<Value> = match v {
            Value::Array(a) => a.clone(),
            Value::Object(m) => m
                .iter()
                .map(|(k, x)| {
                    let mut x = x.clone();
                    if let Some(o) = x.as_object_mut() {
                        o.entry("id").or_insert_with(|| json!(k));
                    }
                    x
                })
                .collect(),
            _ => return Err("interactions must be a list of objects with an 'id' or an object keyed by id".into()),
        };
        let mut parsed = vec![];
        for (i, x) in list.iter().enumerate() {
            if x.get("id").is_none() {
                return Err(format!("interactions[{i}] needs an 'id'"));
            }
            parsed.push(InteractionDef::parse(x)?);
        }
        for d in parsed {
            self.defs.insert(d.id.clone(), d);
        }
        Ok(())
    }

    /// One frame, ignoring `requires` conditions. Prefer [`interact_tick`].
    pub fn tick(&mut self, dt: f64, v: &WorldView, d: &BTreeSet<String>, o: &mut Out) {
        self.update(dt, v, d, |_| true, o);
    }

    /// One frame: pick the focus among usable candidates (`allowed` filters the ones in reach),
    /// track the hold and fire on the trigger.
    pub fn update(&mut self, dt: f64, v: &WorldView, disabled: &BTreeSet<String>, mut allowed: impl FnMut(&InteractionDef) -> bool, o: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.clock += dt;
        let mut best: Option<(f64, &InteractionDef)> = None;
        for d in self.defs.values() {
            let Some(p) = d.world_pos(v) else { continue };
            let dd = dist2d(p, v.player_pos);
            if dd > d.radius || (p[1] - v.player_pos[1]).abs() > MAX_DY {
                continue;
            }
            let ang = if dd < 0.5 { 0.0 } else { look_angle(v, p) };
            if d.facing > 0.0 && d.facing < 180.0 && ang > d.facing {
                continue;
            }
            let score = dd + ang / 90.0;
            if best.as_ref().is_some_and(|(b, _)| *b <= score) {
                continue;
            }
            if blocked(self, d, disabled).is_some() || !allowed(d) {
                continue;
            }
            best = Some((score, d));
        }
        let new_focus = best.map(|(_, d)| d.id.clone());
        if new_focus != self.focus {
            if let Some(old) = &self.focus {
                o.event("interaction_unfocused", json!({"id": old}));
            }
            if let Some(id) = &new_focus {
                if let Some(d) = self.defs.get(id) {
                    o.event("interaction_focused", json!({"id": id, "prompt": d.prompt, "kind": d.kind}));
                }
            }
            self.focus = new_focus;
            self.hold = 0.0;
            self.latched = false;
        }
        if let Some(id) = self.focus.clone() {
            if let Some(d) = self.defs.get(&id) {
                let down = v.action(&d.action);
                let was_down = self.last_actions.iter().any(|a| *a == d.action);
                let mut trigger = false;
                if d.hold <= 0.0 {
                    trigger = down && !was_down;
                } else if down && !self.latched {
                    self.hold += dt;
                    if self.hold >= d.hold {
                        trigger = true;
                        self.latched = true;
                    }
                } else if !down {
                    self.hold = 0.0;
                    self.latched = false;
                }
                if trigger {
                    self.hold = 0.0;
                    self.fire(&id, o);
                }
            }
        }
        if self.last_actions.as_slice() != v.actions {
            self.last_actions = v.actions.to_vec();
        }
    }

    /// Mark one used: queue its actions (see `take_fired`) and raise `interacted`.
    fn fire(&mut self, id: &str, o: &mut Out) {
        let Some(d) = self.defs.get(id) else { return };
        *self.used.entry(id.to_string()).or_insert(0) += 1;
        if d.cooldown > 0.0 {
            self.ready_at.insert(id.to_string(), self.clock + d.cooldown);
        }
        o.event("interacted", json!({"id": id, "kind": d.kind, "by": "player"}));
        self.fired.push((id.to_string(), d.actions.clone()));
        if d.once && self.focus.as_deref() == Some(id) {
            self.focus = None;
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.defs.contains_key(id)
    }

    /// Interactions used since the last call, with their actions to run.
    pub fn take_fired(&mut self) -> Vec<(String, Vec<Action>)> {
        std::mem::take(&mut self.fired)
    }

    /// The focused interaction: id, prompt, hold progress 0..1.
    pub fn focus(&self) -> Option<(String, String, f64)> {
        let id = self.focus.as_ref()?;
        let d = self.defs.get(id)?;
        let prog = if d.hold > 0.0 { (self.hold / d.hold).clamp(0.0, 1.0) } else { 0.0 };
        Some((id.clone(), d.prompt.clone(), prog))
    }

    /// The focused interaction's kind hint (for the animation thread).
    pub fn focus_kind(&self) -> Option<&str> {
        self.defs.get(self.focus.as_ref()?).map(|d| d.kind.as_str())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        if self.focus.as_deref() == Some(id) {
            self.focus = None;
        }
        self.used.remove(id);
        self.ready_at.remove(id);
        self.defs.remove(id).is_some()
    }

    pub fn summary(&self, d: &BTreeSet<String>) -> Value {
        json!({
            "focus": self.focus().map(|(id, prompt, hold)| json!({"id": id, "prompt": prompt, "hold": hold, "kind": self.focus_kind()})),
            "available": self.defs.values().filter(|x| blocked(self, x, d).is_none()).map(|x| x.id.clone()).collect::<Vec<_>>(),
            "used": self.used,
        })
    }
}

/// One frame of interactions with conditions: the call `Gameplay::tick` should make instead of
/// `self.interact.tick(..)` plus `take_fired`. It evaluates `requires` for candidates in reach,
/// then runs the actions of the interactions the player used.
pub fn interact_tick(g: &mut Gameplay, dt: f64, view: &WorldView, out: &mut Out) {
    let mut it = std::mem::take(&mut g.interact);
    {
        let gr: &Gameplay = g;
        it.update(dt, view, &gr.disabled, |d| d.requires.as_ref().is_none_or(|c| c.eval(gr, view)), out);
    }
    let fired = it.take_fired();
    g.interact = it;
    for (id, actions) in fired {
        if g.enabled(&id) {
            g.run_actions(&actions, view, out);
        }
    }
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec {
            name: "interact_use",
            doc: "Use an interaction by id as if the player triggered it (runs its actions, raises interacted). Checks that it is enabled, off cooldown, not used up and its requires condition; force skips those checks; near also demands the player be in reach.",
            params: const { &[p("id", "str", true, "Interaction id."), p("force", "bool", false, "Skip availability and condition checks."), p("near", "bool", false, "Also require the player to be within its radius.")] },
            returns: "{id, kind, actions}",
        },
        OpSpec {
            name: "interact_add",
            doc: "Define (or replace) one interaction from its JSON definition.",
            params: const { &[p("interaction", "obj", true, "{id, prompt, position|entity|actor, radius?, facing?, action?, hold?, cooldown?, once?, requires?, actions, kind?}")] },
            returns: "{id}",
        },
        OpSpec { name: "interact_remove", doc: "Remove an interaction by id.", params: const { &[p("id", "str", true, "Interaction id.")] }, returns: "{removed}" },
        OpSpec {
            name: "interact_list",
            doc: "Every interaction with where it is, how far the player is, whether it is available (and why not), and the current focus.",
            params: const { &[p("radius", "num", false, "Only those within this many metres of the player.")] },
            returns: "{focus, interactions: [{id, kind, prompt, position, distance, available, reason, used}]}",
        },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    let id_param = || p.get("id").and_then(|x| x.as_str()).ok_or("id is required");
    match op {
        "interact_use" => {
            let id = id_param()?;
            let d = g.interact.defs.get(id).cloned().ok_or_else(|| {
                format!("no interaction '{id}' (interactions: {})", g.interact.defs.keys().cloned().collect::<Vec<_>>().join(", "))
            })?;
            let force = p.get("force").and_then(|x| x.as_bool()).unwrap_or(false);
            if !force {
                if let Some(r) = blocked(&g.interact, &d, &g.disabled) {
                    return Err(format!("interaction '{id}' is not available ({r})"));
                }
                if let Some(c) = &d.requires {
                    if !c.eval(g, v) {
                        return Err(format!("interaction '{id}': its requires condition does not hold ({})", c.raw()));
                    }
                }
            }
            if p.get("near").and_then(|x| x.as_bool()).unwrap_or(false) {
                let pos = d.world_pos(v).ok_or_else(|| format!("interaction '{id}': its entity or actor is not in view"))?;
                if dist2d(pos, v.player_pos) > d.radius {
                    return Err(format!("interaction '{id}': the player is {:.1} m away (radius {})", dist2d(pos, v.player_pos), d.radius));
                }
            }
            g.interact.fire(id, o);
            let fired = g.interact.take_fired();
            for (_, actions) in &fired {
                g.run_actions(actions, v, o);
            }
            Ok(json!({"id": id, "kind": d.kind, "actions": d.actions.len()}))
        }
        "interact_add" => {
            let x = p.get("interaction").ok_or("interaction is required")?;
            let d = InteractionDef::parse(x)?;
            let id = d.id.clone();
            g.interact.defs.insert(id.clone(), d);
            Ok(json!({"id": id}))
        }
        "interact_remove" => {
            let id = id_param()?;
            Ok(json!({"removed": g.interact.remove(id)}))
        }
        "interact_list" => {
            let radius = p.get("radius").and_then(|x| x.as_f64());
            let it = &g.interact;
            let list: Vec<Value> = it
                .defs
                .values()
                .filter_map(|d| {
                    let pos = d.world_pos(v);
                    let distance = pos.map(|q| dist2d(q, v.player_pos));
                    if let (Some(r), Some(dd)) = (radius, distance) {
                        if dd > r {
                            return None;
                        }
                    } else if radius.is_some() {
                        return None;
                    }
                    let reason = blocked(it, d, &g.disabled).or_else(|| if d.requires.as_ref().is_some_and(|c| !c.eval(g, v)) { Some("requires") } else { None });
                    Some(json!({"id": d.id, "kind": d.kind, "prompt": d.prompt, "position": pos, "distance": distance.map(|x| (x * 10.0).round() / 10.0),
                                "available": reason.is_none(), "reason": reason, "used": it.used.get(&d.id).copied().unwrap_or(0)}))
                })
                .collect();
            Ok(json!({"focus": it.focus().map(|(id, prompt, hold)| json!({"id": id, "prompt": prompt, "hold": hold})), "interactions": list}))
        }
        _ => Err(format!("no interact op '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Value {
        json!([
            {"id": "door", "prompt": "{interact} Open the door", "position": [0, 0, -2], "kind": "door", "once": true,
             "actions": [{"do": "set", "var": "door_open", "value": true}]},
            {"id": "safe", "prompt": "{interact} Crack the safe", "position": [0, 0, -1.5], "hold": 1.0, "requires": {"item": "drill"},
             "actions": [{"do": "add", "var": "cracked", "amount": 1}]},
            {"id": "ruth", "prompt": "{talk} Talk", "actor": "ruth", "action": "talk", "kind": "talk", "cooldown": 5,
             "actions": [{"do": "add", "var": "talks", "amount": 1}]}
        ])
    }

    fn frame<'a>(actions: &'a [String], actors: &'a [ActorView]) -> WorldView<'a> {
        let mut w = WorldView::empty();
        w.actions = actions;
        w.actors = actors;
        w
    }

    #[test]
    fn parses_and_reports_errors() {
        let mut i = Interactions::default();
        i.define(&defs()).unwrap();
        assert!(i.has("door") && i.defs["door"].radius == 2.0 && i.defs["door"].facing == 60.0);
        let e = i.define(&json!([{"id": "x", "actions": []}])).unwrap_err();
        assert!(e.contains("exactly one of position"), "{e}");
        let e = i.define(&json!({"y": {"position": [0, 0, 0], "promt": "typo"}})).unwrap_err();
        assert!(e.contains("interaction 'y'") && e.contains("promt"), "{e}");
        let e = i.define(&json!([{"id": "z", "position": [0, 0, 0], "actions": [{"do": "nope"}]}])).unwrap_err();
        assert!(e.contains("interaction 'z'"), "{e}");
        assert!(i.define(&json!([{"id": "bad id", "position": [0, 0, 0]}])).is_err());
    }

    #[test]
    fn focus_picks_closest_in_view_and_press_fires_once() {
        let mut g = Gameplay::default();
        g.interact.define(&defs()).unwrap();
        let none: Vec<String> = vec![];
        let press = vec!["interact".to_string()];
        let mut out = Out::default();
        // the safe (1.5 m) is closer but needs a drill: the door wins
        interact_tick(&mut g, 0.1, &frame(&none, &[]), &mut out);
        assert_eq!(g.interact.focus().unwrap().0, "door");
        assert!(out.events.iter().any(|e| e.kind == "interaction_focused"));
        interact_tick(&mut g, 0.1, &frame(&press, &[]), &mut out);
        interact_tick(&mut g, 0.1, &frame(&press, &[]), &mut out); // held: no second fire
        assert!(g.flag("door_open"));
        assert_eq!(out.events.iter().filter(|e| e.kind == "interacted").count(), 1);
        // once: gone from focus
        interact_tick(&mut g, 0.1, &frame(&none, &[]), &mut out);
        assert!(g.interact.focus().is_none());
        // facing away: nothing
        g.interact.used.clear();
        let mut w = frame(&none, &[]);
        w.player_yaw = 180.0;
        interact_tick(&mut g, 0.1, &w, &mut out);
        assert!(g.interact.focus().is_none());
    }

    #[test]
    fn hold_progress_and_requires() {
        let mut g = Gameplay::default();
        g.interact.define(&defs()).unwrap();
        g.interact.remove("door");
        let press = vec!["interact".to_string()];
        let mut out = Out::default();
        interact_tick(&mut g, 0.1, &frame(&press, &[]), &mut out);
        assert!(g.interact.focus().is_none()); // no drill
        // the old tick ignores requires
        g.interact.tick(0.1, &frame(&press, &[]), &BTreeSet::new(), &mut out);
        assert_eq!(g.interact.focus().unwrap().0, "safe");
        g.interact.take_fired();
        g.inventory.add("drill", 1, &mut out).unwrap();
        for _ in 0..5 {
            interact_tick(&mut g, 0.1, &frame(&press, &[]), &mut out);
        }
        let (_, prompt, prog) = g.interact.focus().unwrap();
        assert!(prompt.contains("{interact}") && prog > 0.3 && prog < 0.7, "{prog}");
        for _ in 0..6 {
            interact_tick(&mut g, 0.1, &frame(&press, &[]), &mut out);
        }
        assert_eq!(g.num("cracked"), 1.0);
    }

    #[test]
    fn actor_anchor_cooldown_and_disabled() {
        let mut g = Gameplay::default();
        g.interact.define(&defs()).unwrap();
        g.disabled.insert("door".into());
        let actors = [ActorView { id: 9, pos: [1.0, 0.0, -1.0], yaw: 0.0, tags: vec!["ruth".into()], name: "Ruth".into() }];
        let talk = vec!["talk".to_string()];
        let none: Vec<String> = vec![];
        let mut out = Out::default();
        interact_tick(&mut g, 0.1, &frame(&talk, &actors), &mut out);
        assert_eq!(g.num("talks"), 1.0);
        interact_tick(&mut g, 0.1, &frame(&none, &actors), &mut out);
        interact_tick(&mut g, 0.1, &frame(&talk, &actors), &mut out);
        assert_eq!(g.num("talks"), 1.0); // cooling down
        for _ in 0..60 {
            interact_tick(&mut g, 0.1, &frame(&none, &actors), &mut out);
        }
        interact_tick(&mut g, 0.1, &frame(&talk, &actors), &mut out);
        assert_eq!(g.num("talks"), 2.0);
        assert!(out.events.iter().any(|e| e.kind == "interacted" && e.data["kind"] == json!("talk")));
    }

    #[test]
    fn ops_and_save_round_trip() {
        let mut g = Gameplay::default();
        let v = WorldView::empty();
        let mut out = Out::default();
        call(&mut g, "interact_add", &json!({"interaction": defs()[0]}), &v, &mut out).unwrap();
        call(&mut g, "interact_add", &json!({"interaction": defs()[1]}), &v, &mut out).unwrap();
        let e = call(&mut g, "interact_use", &json!({"id": "safe"}), &v, &mut out).unwrap_err();
        assert!(e.contains("requires"), "{e}");
        call(&mut g, "interact_use", &json!({"id": "door"}), &v, &mut out).unwrap();
        assert!(g.flag("door_open"));
        assert!(call(&mut g, "interact_use", &json!({"id": "door"}), &v, &mut out).unwrap_err().contains("used"));
        assert!(call(&mut g, "interact_use", &json!({"id": "nope"}), &v, &mut out).unwrap_err().contains("door"));
        let l = call(&mut g, "interact_list", &json!({}), &v, &mut out).unwrap();
        assert_eq!(l["interactions"].as_array().unwrap().len(), 2);
        assert_eq!(l["interactions"][1]["reason"], json!("requires"));
        let s = serde_json::to_value(&g.interact).unwrap();
        let back: Interactions = serde_json::from_value(s).unwrap();
        assert_eq!(back.defs, g.interact.defs);
        assert_eq!(back.used["door"], 1);
        assert_eq!(call(&mut g, "interact_remove", &json!({"id": "door"}), &v, &mut out).unwrap()["removed"], json!(true));
        assert!(!g.interact.has("door"));
    }

    #[test]
    fn entity_anchor_out_of_view_and_summary() {
        let mut i = Interactions::default();
        i.define(&json!({"atm": {"prompt": "{interact} ATM", "entity": 42, "radius": 3}})).unwrap();
        let none: Vec<String> = vec![];
        let mut out = Out::default();
        i.tick(0.1, &frame(&none, &[]), &BTreeSet::new(), &mut out);
        assert!(i.focus().is_none()); // entity not in view
        let actors = [ActorView { id: 42, pos: [0.0, 0.0, -2.5], yaw: 0.0, tags: vec![], name: String::new() }];
        i.tick(0.1, &frame(&none, &actors), &BTreeSet::new(), &mut out);
        assert_eq!(i.focus().unwrap().1, "{interact} ATM");
        let s = i.summary(&BTreeSet::from(["atm".to_string()]));
        assert_eq!(s["available"], json!([]));
        assert_eq!(s["focus"]["kind"], json!("use"));
    }
}
