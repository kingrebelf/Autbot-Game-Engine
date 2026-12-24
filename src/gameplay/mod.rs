//! Gameplay framework: data-driven missions and the reusable systems open-world games are made of.
//!
//! Everything here is plain data plus rules. A game describes its missions, items, shops, factions,
//! crimes, weapons, phone contacts and side activities in JSON (files in `missions/` and `gameplay/`
//! beside the game, or sent by an agent through the tools), and the engine runs them. Nothing a game
//! does needs a change to the engine's Rust code or a rebuild.
//!
//! This module does not know about the renderer, the scripts or the agent API: it reads the world
//! through a [`WorldView`] each frame and asks for things to be done in the world through
//! [`Effect`]s (show a toast, call any engine tool, run a script, save a checkpoint). The engine
//! glue lives in `gameplay_api.rs`. That split keeps every rule testable on its own and lets the
//! mission simulator play a whole campaign without the engine.
//!
//! Systems:
//! - [`mission`]: mission graphs (objectives, triggers, dialogue, branches, checkpoints, failure, rewards)
//! - [`cond`]: conditions on the game state that missions, choices, shops and interactions test
//! - [`validate`] / [`simulate`]: static checks of a mission and an automatic play-through of every branch
//! - [`inventory`], [`economy`] (money, shops), [`property`] (owned places, businesses), [`progression`] (XP, levels, skills)
//! - [`reputation`] (player reputation and faction relations), [`law`] (crimes, witnesses, wanted level,
//!   police response, pursuit and search), [`stealth`] (perception and detection)
//! - [`combat`] (health, armour, weapons, damage, cover), [`interact`] (contextual actions),
//!   [`phone`] (contacts, messages, calls), [`activities`] (side activities and minigames)

#![allow(dead_code)] // a library-style API: games and agents use more of it than the engine itself

pub mod activities;
pub mod combat;
pub mod cond;
pub mod economy;
pub mod interact;
pub mod inventory;
pub mod law;
pub mod mission;
pub mod phone;
pub mod progression;
pub mod property;
pub mod reputation;
pub mod simulate;
pub mod stealth;
#[cfg(test)]
mod stress;
pub mod tidy;
pub mod validate;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub use cond::Cond;

/// Something that happened in the game: a mission started, an item was bought, a crime was
/// reported. Events go to agents (`poll_events`), to scripts, and back into missions, whose
/// objectives can wait for them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameEvent {
    pub kind: String,
    #[serde(default)]
    pub data: Value,
}

impl GameEvent {
    pub fn new(kind: &str, data: Value) -> Self {
        GameEvent { kind: kind.to_string(), data }
    }
}

/// Something the game asks the engine to do in the world. The glue carries these out after each
/// update. `Call` reaches every engine tool, so a mission can spawn NPCs, vehicles, lights,
/// particles, plan a settlement or change the weather without new Rust code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum Effect {
    /// A short message at the bottom of the screen.
    Toast { text: String, seconds: f32 },
    /// Show or replace a game UI widget (fields as the `ui_show` tool takes them).
    Ui { id: String, fields: Value },
    /// Remove every game UI widget whose id starts with this.
    UiRemove { prefix: String },
    /// Call an engine tool, for example `{"method": "spawn_npc", "params": {...}}`.
    Call { method: String, params: Value },
    /// Run a Rhai script once.
    Script { source: String },
    /// Write a save game to this slot.
    Save { slot: String },
    /// Play a sound (a built-in name or a .wav), at a site-frame position or on the listener.
    Sound { name: String, position: Option<[f64; 3]> },
    /// Teleport the player (used by the live mission auto-player and by missions that move the player).
    Teleport { position: [f64; 3] },
}

/// Collects what a system did during one call: events to report and effects to carry out.
#[derive(Default, Debug)]
pub struct Out {
    pub events: Vec<GameEvent>,
    pub effects: Vec<Effect>,
}

impl Out {
    pub fn event(&mut self, kind: &str, data: Value) {
        self.events.push(GameEvent::new(kind, data));
    }
    pub fn toast(&mut self, text: impl Into<String>) {
        self.effects.push(Effect::Toast { text: text.into(), seconds: 3.0 });
    }
    pub fn effect(&mut self, e: Effect) {
        self.effects.push(e);
    }
}

/// An NPC, police officer, guard, enemy or any other entity the game systems care about, as the
/// engine saw it this frame. Entities become actors by their tags (see `gameplay_api.rs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActorView {
    pub id: u32,
    pub pos: [f64; 3],
    /// Degrees; 0 faces -Z (north), 90 faces +X (east), like the rest of the engine.
    pub yaw: f64,
    pub tags: Vec<String>,
    #[serde(default)]
    pub name: String,
}

impl ActorView {
    pub fn has_tag(&self, t: &str) -> bool {
        self.tags.iter().any(|x| x == t)
    }
    /// Unit vector the actor faces, on the ground plane.
    pub fn facing(&self) -> [f64; 2] {
        let r = self.yaw.to_radians();
        [r.sin(), -r.cos()]
    }
}

/// What the game systems may read about the world in one frame. The engine fills it; tests and the
/// simulator build it by hand.
pub struct WorldView<'a> {
    /// Simulated seconds since the game started (the gameplay clock).
    pub time: f64,
    /// Solar time of day in hours, and the day number.
    pub time_of_day: f64,
    pub day: f64,
    /// Player position in the site frame (x east, y up, z south), facing in degrees.
    pub player_pos: [f64; 3],
    pub player_yaw: f64,
    /// Player state the systems care about.
    pub player_crouched: bool,
    pub player_running: bool,
    pub player_in_vehicle: bool,
    /// m/s, of the player or the vehicle they drive.
    pub player_speed: f64,
    /// How lit the player is, 0 (dark) .. 1 (noon sun); stealth uses it.
    pub light: f64,
    /// Tagged entities the systems watch (NPCs, police, guards, targets).
    pub actors: &'a [ActorView],
    /// Engine events from this frame (entity_hit, npc_arrived, vehicle_damage, action...), which
    /// mission objectives and systems may react to.
    pub engine_events: &'a [GameEvent],
    /// Input actions held this frame.
    pub actions: &'a [String],
    /// Is there a clear line of sight between two points? None means "assume yes".
    pub line_of_sight: Option<&'a dyn Fn([f64; 3], [f64; 3]) -> bool>,
    /// Evaluates a `{"script": ...}` condition. None means such conditions are false.
    pub eval_script: Option<&'a dyn Fn(&str) -> Option<bool>>,
}

impl<'a> WorldView<'a> {
    /// An empty world at the origin (tests, the simulator).
    pub fn empty() -> WorldView<'static> {
        WorldView {
            time: 0.0,
            time_of_day: 12.0,
            day: 0.0,
            player_pos: [0.0; 3],
            player_yaw: 0.0,
            player_crouched: false,
            player_running: false,
            player_in_vehicle: false,
            player_speed: 0.0,
            light: 1.0,
            actors: &[],
            engine_events: &[],
            actions: &[],
            line_of_sight: None,
            eval_script: None,
        }
    }
    pub fn can_see(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        match self.line_of_sight {
            Some(f) => f(a, b),
            None => true,
        }
    }
    pub fn action(&self, name: &str) -> bool {
        self.actions.iter().any(|a| a == name)
    }
}

pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn dist2d(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Names used as ids for items, missions, factions, nodes...: kept to a safe alphabet so they work
/// as file names, JSON keys and script strings.
pub fn check_id(what: &str, id: &str) -> Result<(), String> {
    let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
    if ok { Ok(()) } else { Err(format!("{what} id '{id}' must be 1-64 letters, digits, '_', '-' or '.'")) }
}

/// One thing a mission node, a dialogue choice, a shop, an interaction, a phone reply or an activity
/// can do. Written in JSON as `{"do": "give_item", "item": "keycard"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Set a world-state variable (a flag is a variable set to true).
    Set { var: String, value: Value },
    /// Add to a numeric variable (missing counts as 0).
    Add { var: String, amount: f64 },
    GiveItem { item: String, #[serde(default = "one")] count: u32 },
    TakeItem { item: String, #[serde(default = "one")] count: u32 },
    /// Give (positive) or take (negative) money.
    Money { amount: i64, #[serde(default)] reason: String },
    /// Change the player's reputation on an axis (respect, police, a district, a faction id...).
    Reputation { axis: String, amount: f64 },
    /// Change how a faction feels about the player (propagates to its allies and enemies).
    Faction { faction: String, amount: f64 },
    /// Experience points; may level the player up.
    Xp { amount: u64, #[serde(default)] skill: String },
    /// Set the wanted level (0 clears it) or add stars.
    Wanted { #[serde(default)] level: Option<u8>, #[serde(default)] add: Option<i8> },
    /// Report a crime as if it happened at the player's position (witnesses, police, wanted level).
    Crime { crime: String, #[serde(default)] witnessed: bool },
    /// Heal (positive) or hurt (negative) the player.
    Health { amount: f64 },
    /// Give a weapon and optionally ammo.
    GiveWeapon { weapon: String, #[serde(default)] ammo: u32 },
    /// Hand over a property (or take it away with `owned: false`).
    Property { property: String, #[serde(default = "yes")] owned: bool },
    /// Phone: a text message from a contact (with optional replies), or an incoming call.
    Text { from: String, text: String, #[serde(default)] replies: Vec<phone::Reply> },
    Call { from: String, #[serde(default)] lines: Vec<String>, #[serde(default)] then: Vec<Action> },
    /// Unlock a phone contact.
    Contact { contact: String },
    /// Start, stop or unlock another mission.
    StartMission { mission: String },
    StopMission { mission: String },
    UnlockMission { mission: String },
    /// Make an interaction, shop, activity or anything with this id available or not.
    Enable { id: String, #[serde(default = "yes")] on: bool },
    /// Start a side activity.
    StartActivity { activity: String },
    Toast { text: String, #[serde(default = "three")] seconds: f32 },
    /// Call any engine tool.
    Tool { method: String, #[serde(default)] params: Value },
    /// Run a Rhai script.
    Script { source: String },
    /// Raise a game event (missions and scripts can wait for it).
    Emit { event: String, #[serde(default)] data: Value },
    Sound { name: String, #[serde(default)] position: Option<[f64; 3]> },
    /// Write a save game.
    Save { #[serde(default = "checkpoint_slot")] slot: String },
    /// Do these only if a condition holds.
    If { #[serde(rename = "if")] cond: Cond, #[serde(default)] then: Vec<Action>, #[serde(default, rename = "else")] otherwise: Vec<Action> },
}

fn one() -> u32 {
    1
}
fn yes() -> bool {
    true
}
fn three() -> f32 {
    3.0
}
fn checkpoint_slot() -> String {
    "checkpoint".into()
}

/// The whole game state the framework keeps: saved with save games and scenes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gameplay {
    /// World-state variables and flags any mission, script or agent can read and write.
    pub vars: BTreeMap<String, Value>,
    /// Ids switched off with `{"do": "enable", "on": false}` (interactions, shops, activities, missions).
    pub disabled: std::collections::BTreeSet<String>,
    pub missions: mission::Missions,
    pub inventory: inventory::Inventory,
    pub economy: economy::Economy,
    pub property: property::Properties,
    pub progression: progression::Progression,
    pub reputation: reputation::Reputation,
    pub law: law::Law,
    pub stealth: stealth::Stealth,
    pub combat: combat::Combat,
    pub interact: interact::Interactions,
    pub phone: phone::Phone,
    pub activities: activities::Activities,
    /// The gameplay clock in simulated seconds (advances with `tick`).
    pub time: f64,
    /// True while the missions are taken out to run (their actions then queue mission changes).
    #[serde(skip)]
    pub missions_out: bool,
    /// Mission starts, stops and unlocks asked for while the missions were out.
    #[serde(skip)]
    pub mission_ops: Vec<Action>,
    /// Each mission's state (and outcome) as conditions see it while the missions are out.
    #[serde(skip)]
    pub mission_view: BTreeMap<String, (String, Option<String>)>,
    /// Events raised after the missions last looked (by a tool, a script, a reward or another
    /// mission): they are shown to every system on the next tick, so none is lost between frames.
    #[serde(skip)]
    pub carried: Vec<GameEvent>,
    /// Where in the current `Out` the events not yet in `carried` start (see `events_so_far`).
    #[serde(skip)]
    pub out_base: usize,
}

/// Events kept between two ticks.
const MAX_CARRIED: usize = 4096;

/// Numbers in the game state stay finite: JSON has no infinity, so one would be lost in a save.
pub fn finite(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(-1e15, 1e15) }
}

/// How many nested `if` actions or mission-start chains run before the framework stops (a mission
/// that starts itself would otherwise loop forever).
const MAX_ACTION_DEPTH: usize = 16;

impl Gameplay {
    /// A numeric variable (missing or not a number counts as 0).
    pub fn num(&self, var: &str) -> f64 {
        self.vars.get(var).and_then(|v| v.as_f64().or_else(|| v.as_bool().map(|b| b as i32 as f64))).unwrap_or(0.0)
    }

    /// True when a variable is set to something other than false, 0, "" or null.
    pub fn flag(&self, var: &str) -> bool {
        match self.vars.get(var) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
            Some(Value::String(s)) => !s.is_empty(),
            Some(_) => true,
        }
    }

    pub fn enabled(&self, id: &str) -> bool {
        !self.disabled.contains(id)
    }

    /// Carry out a list of actions. Errors (an unknown item, not enough money) are reported as
    /// `action_failed` events and the rest still run, so one typo does not stall a mission.
    pub fn run_actions(&mut self, actions: &[Action], view: &WorldView, out: &mut Out) {
        self.run_actions_depth(actions, view, out, 0);
    }

    fn run_actions_depth(&mut self, actions: &[Action], view: &WorldView, out: &mut Out, depth: usize) {
        if depth > MAX_ACTION_DEPTH {
            out.event("action_failed", json!({"error": "actions nested too deep (a mission or action that starts itself?)"}));
            return;
        }
        for a in actions {
            if let Err(e) = self.run_action(a, view, out, depth) {
                out.event("action_failed", json!({"action": a, "error": e}));
            }
        }
    }

    fn run_action(&mut self, a: &Action, view: &WorldView, out: &mut Out, depth: usize) -> Result<(), String> {
        match a {
            Action::Set { var, value } => {
                let old = self.vars.insert(var.clone(), value.clone());
                if old.as_ref() != Some(value) {
                    out.event("var_changed", json!({"var": var, "value": value}));
                }
            }
            Action::Add { var, amount } => {
                let v = finite(self.num(var) + amount);
                self.vars.insert(var.clone(), json!(v));
                out.event("var_changed", json!({"var": var, "value": v}));
            }
            Action::GiveItem { item, count } => {
                self.inventory.give(item, *count, out)?;
            }
            Action::TakeItem { item, count } => {
                self.inventory.take_back(item, *count, out)?;
            }
            Action::Money { amount, reason } => {
                self.economy.add_money(*amount, reason, out)?;
            }
            Action::Reputation { axis, amount } => {
                self.reputation.change(axis, *amount, out);
            }
            Action::Faction { faction, amount } => {
                self.reputation.change_faction(faction, *amount, out)?;
            }
            Action::Xp { amount, skill } => {
                self.progression.add_xp(*amount, skill, out);
            }
            Action::Wanted { level, add } => {
                let cur = self.law.wanted_level() as i32;
                let to = match (level, add) {
                    (Some(l), _) => *l as i32,
                    (None, Some(d)) => cur + *d as i32,
                    (None, None) => return Err("wanted: pass level or add".into()),
                };
                self.law.set_wanted(to.clamp(0, law::MAX_WANTED as i32) as u8, view, out);
            }
            Action::Crime { crime, witnessed } => {
                self.commit_crime(crime, view.player_pos, *witnessed, view, out)?;
            }
            Action::Health { amount } => {
                self.combat.heal_player(*amount, out);
            }
            Action::GiveWeapon { weapon, ammo } => {
                self.combat.give_weapon(weapon, *ammo, out)?;
            }
            Action::Property { property, owned } => {
                self.property.set_owned(property, *owned, out)?;
            }
            Action::Text { from, text, replies } => {
                self.phone.receive_text(from, text, replies.clone(), self.time, out);
            }
            Action::Call { from, lines, then } => {
                self.phone.incoming_call(from, lines.clone(), then.clone(), self.time, out);
            }
            Action::Contact { contact } => {
                self.phone.unlock_contact(contact, out)?;
            }
            Action::StartMission { .. } | Action::StopMission { .. } | Action::UnlockMission { .. } if self.missions_out => {
                if self.mission_ops.len() < 64 {
                    self.mission_ops.push(a.clone());
                }
            }
            Action::StartMission { mission } => {
                let r = self.with_missions(|ms, g| ms.start(mission, g, view, out, depth + 1));
                r?;
            }
            Action::StopMission { mission } => {
                self.missions.stop(mission, out);
            }
            Action::UnlockMission { mission } => {
                self.missions.unlock(mission, out)?;
            }
            Action::Enable { id, on } => {
                let changed = if *on { self.disabled.remove(id) } else { self.disabled.insert(id.clone()) };
                if changed {
                    out.event(if *on { "enabled" } else { "disabled" }, json!({"id": id}));
                }
            }
            Action::StartActivity { activity } => {
                activities::start_from_action(self, activity, view, out)?;
            }
            Action::Toast { text, seconds } => out.effect(Effect::Toast { text: text.clone(), seconds: *seconds }),
            Action::Tool { method, params } => out.effect(Effect::Call { method: method.clone(), params: params.clone() }),
            Action::Script { source } => out.effect(Effect::Script { source: source.clone() }),
            Action::Emit { event, data } => out.event(event, data.clone()),
            Action::Sound { name, position } => out.effect(Effect::Sound { name: name.clone(), position: *position }),
            Action::Save { slot } => out.effect(Effect::Save { slot: slot.clone() }),
            Action::If { cond, then, otherwise } => {
                let branch = if cond.eval(self, view) { then } else { otherwise };
                let branch = branch.clone();
                self.run_actions_depth(&branch, view, out, depth + 1);
            }
        }
        Ok(())
    }

    /// Commit a crime with the actors that are still alive as witnesses.
    pub fn commit_crime(&mut self, crime: &str, pos: [f64; 3], witnessed: bool, view: &WorldView, out: &mut Out) -> Result<(), String> {
        let alive = self.living(view.actors);
        let v = WorldView { actors: alive.as_deref().unwrap_or(view.actors), ..*view };
        self.law.commit(crime, pos, witnessed, &v, out)
    }

    /// Commit the crime a combat event names. A game with its own catalog may call it something
    /// else, or not have it: the nearest crime it knows is used, or none.
    pub fn commit_combat_crime(&mut self, crime: &str, pos: [f64; 3], witnessed: bool, view: &WorldView, out: &mut Out) -> Result<(), String> {
        let also: &[&str] = match crime {
            "cop_killing" | "cop_killer" => &["cop_killing", "cop_killer", "murder"],
            "shots_fired" => &["shots_fired", ""],
            _ => &[],
        };
        let known = std::iter::once(crime).chain(also.iter().copied()).find(|c| self.law.crimes.contains_key(*c));
        match known {
            Some(c) => self.commit_crime(c, pos, witnessed, view, out),
            None if also.contains(&"") => Ok(()),
            None => self.commit_crime(crime, pos, witnessed, view, out),
        }
    }

    /// The actors without the dead (a body neither witnesses a crime nor spots the player). None
    /// when everybody is alive, so nothing is copied in the usual case.
    fn living(&self, actors: &[ActorView]) -> Option<Vec<ActorView>> {
        let dead = |a: &ActorView| self.combat.actors.get(&a.id).is_some_and(|f| f.dead);
        actors.iter().any(dead).then(|| actors.iter().filter(|a| !dead(a)).cloned().collect())
    }

    /// How many events a mission node entered now must skip on the next tick: everything raised
    /// before it was entered.
    pub fn events_so_far(&self, out: &Out) -> usize {
        self.carried.len() + out.events.len().saturating_sub(self.out_base)
    }

    /// Keep the events of `out` not seen by the systems yet for the next tick. The engine calls it
    /// once it is done with an `Out` (after a tool, a script request or the end of a frame).
    pub fn carry(&mut self, out: &Out) {
        self.carried.extend(out.events.iter().skip(self.out_base).cloned());
        let extra = self.carried.len().saturating_sub(MAX_CARRIED);
        self.carried.drain(..extra);
        self.out_base = 0;
    }

    /// One frame of every system. Engine events and the game's own events are fed to missions,
    /// so an objective can wait for "item_bought" as easily as for "entity_hit". Events raised since
    /// the last tick (see `carry`) come first.
    pub fn tick(&mut self, dt: f64, view: &WorldView, out: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.time += dt;
        let first = out.events.len();
        let mut seen = std::mem::take(&mut self.carried);
        let carried = seen.len();
        seen.extend(view.engine_events.iter().cloned());
        let view = &WorldView { engine_events: &seen, ..*view };
        {
            // the dead neither witness, chase nor listen
            let alive = self.living(view.actors);
            let v = WorldView { actors: alive.as_deref().unwrap_or(view.actors), ..*view };
            law::law_tick(self, dt, &v, out);
            stealth::stealth_tick(self, dt, &v, out);
        }
        self.combat.tick(dt, view, out);
        interact::interact_tick(self, dt, view, out);
        self.economy.tick(dt, view, out);
        self.inventory.deliver_waiting(out);
        let mut props = std::mem::take(&mut self.property);
        props.tick(dt, view, self, out);
        self.property = props;
        phone::phone_tick(self, dt, view, out);
        activities::activities_tick(self, dt, view, out);
        // missions see this frame's engine events plus everything the systems raised so far
        let mut all = seen.clone();
        all.extend(out.events.iter().skip(first).cloned());
        self.out_base = out.events.len();
        self.with_missions(|ms, g| ms.tick_from(dt, view, &all, carried, g, out));
        self.flush_mission_ops(view, out);
        // level-up rewards and perks (may start missions)
        progression::apply_rewards(self, view, out);
        self.flush_mission_ops(view, out);
        // what missions and rewards raised is seen by everything on the next tick
        self.carry(out);
        self.out_base = out.events.len();
    }

    /// Carry out mission starts, stops and unlocks that mission actions asked for.
    pub fn flush_mission_ops(&mut self, view: &WorldView, out: &mut Out) {
        for _ in 0..MAX_ACTION_DEPTH {
            if self.mission_ops.is_empty() || self.missions_out {
                return;
            }
            let ops = std::mem::take(&mut self.mission_ops);
            self.run_actions(&ops, view, out);
        }
    }

    /// Load game definitions (items, shops, factions, crimes, weapons, contacts, activities,
    /// properties, interactions, missions, starting variables) from one JSON document. Every key is
    /// optional; definitions with the same id replace the old ones. Returns warnings.
    pub fn define(&mut self, v: &Value) -> Result<Vec<String>, String> {
        let obj = v.as_object().ok_or("gameplay definitions must be a JSON object")?;
        let mut warnings = vec![];
        for k in obj.keys() {
            if !DEFINE_KEYS.contains(&k.as_str()) {
                warnings.push(format!("unknown key '{k}' (known: {})", DEFINE_KEYS.join(", ")));
            }
        }
        if let Some(vars) = obj.get("vars").and_then(|x| x.as_object()) {
            for (k, val) in vars {
                self.vars.entry(k.clone()).or_insert_with(|| val.clone());
            }
        }
        if let Some(x) = obj.get("items") {
            self.inventory.define(x)?;
        }
        if let Some(x) = obj.get("shops") {
            self.economy.define_shops(x)?;
        }
        if let Some(x) = obj.get("money") {
            self.economy.set_start_money(x.as_i64().ok_or("money must be a whole number")?)?;
        }
        if let Some(x) = obj.get("properties") {
            self.property.define(x)?;
        }
        if let Some(x) = obj.get("progression") {
            self.progression.define(x)?;
        }
        if let Some(x) = obj.get("factions") {
            self.reputation.define(x)?;
        }
        if let Some(x) = obj.get("crimes") {
            self.law.define(x)?;
        }
        if let Some(x) = obj.get("law") {
            self.law.configure(x)?;
        }
        if let Some(x) = obj.get("stealth") {
            self.stealth.configure(x)?;
        }
        if let Some(x) = obj.get("weapons") {
            self.combat.define_weapons(x)?;
        }
        if let Some(x) = obj.get("combat") {
            self.combat.configure(x)?;
        }
        if let Some(x) = obj.get("interactions") {
            self.interact.define(x)?;
        }
        if let Some(x) = obj.get("contacts") {
            self.phone.define(x)?;
        }
        if let Some(x) = obj.get("activities") {
            self.activities.define(x)?;
        }
        if let Some(x) = obj.get("inventory") {
            self.inventory.configure(x)?;
        }
        if let Some(x) = obj.get("economy") {
            self.economy.configure(x)?;
        }
        warnings.extend(self.economy.check(&self.inventory));
        if let Some(x) = obj.get("missions") {
            let list: Vec<Value> = match x {
                Value::Array(a) => a.clone(),
                Value::Object(m) => m.values().cloned().collect(),
                _ => return Err("missions must be a list of mission graphs".into()),
            };
            let parsed: Vec<mission::Mission> = list.iter().map(mission::Mission::parse).collect::<Result<_, _>>()?;
            warnings.extend(self.add_missions(parsed)?);
        }
        Ok(warnings)
    }

    /// Add several missions at once and validate them together (so missions that unlock or require
    /// each other do not warn about each other). Refuses all of them if any has errors.
    pub fn add_missions(&mut self, list: Vec<mission::Mission>) -> Result<Vec<String>, String> {
        let backup = self.missions.defs.clone();
        for m in &list {
            self.missions.defs.insert(m.id.clone(), m.clone());
        }
        let mut warnings = vec![];
        let mut errors = vec![];
        for m in &list {
            let report = validate::validate(m, self);
            warnings.extend(report.warnings.iter().map(|w| format!("mission {}: {w}", m.id)));
            errors.extend(report.errors.iter().map(|e| format!("mission {}: {e}", m.id)));
        }
        self.missions.defs = backup;
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        for m in list {
            self.missions.add(m);
        }
        Ok(warnings)
    }

    /// A summary for `gameplay_state`: everything a player would see on their HUD and in their
    /// journal, inventory, phone and map.
    pub fn summary(&self) -> Value {
        json!({
            "time": self.time,
            "vars": self.vars,
            "money": self.economy.money,
            "missions": self.missions.summary(),
            "inventory": self.inventory.summary(),
            "properties": self.property.summary(),
            "progression": self.progression.summary(),
            "reputation": self.reputation.summary(),
            "law": self.law.summary(),
            "stealth": self.stealth.summary(),
            "combat": self.combat.summary(),
            "interactions": self.interact.summary(&self.disabled),
            "phone": self.phone.summary(),
            "activities": self.activities.summary(),
            "disabled": self.disabled,
        })
    }

    /// Everything a mission can name, with display names: what the mission editor offers while typing.
    pub fn catalog(&self) -> Value {
        fn list<'a>(it: impl Iterator<Item = (&'a String, &'a str)>) -> Vec<Value> {
            it.map(|(id, name)| json!({"id": id, "name": name})).collect()
        }
        let mut speakers = std::collections::BTreeSet::new();
        let mut moods = std::collections::BTreeSet::new();
        let mut voices = std::collections::BTreeSet::new();
        for m in self.missions.defs.values() {
            for n in m.nodes.values() {
                if let mission::NodeDef::Dialogue { lines, .. } = n {
                    for l in lines {
                        for (set, s) in [(&mut speakers, &l.speaker), (&mut moods, &l.mood), (&mut voices, &l.voice)] {
                            if !s.is_empty() {
                                set.insert(s.clone());
                            }
                        }
                    }
                }
            }
        }
        json!({
            "items": list(self.inventory.defs.values().map(|d| (&d.id, d.name.as_str()))),
            "shops": self.economy.shops.values().map(|d| json!({"id": d.id, "name": d.name, "position": d.position, "items": d.stock.iter().map(|s| &s.item).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "weapons": list(self.combat.weapons.values().map(|d| (&d.id, d.name.as_str()))),
            "factions": list(self.reputation.factions.values().map(|d| (&d.id, d.name.as_str()))),
            "axes": self.reputation.axes.keys().collect::<Vec<_>>(),
            "crimes": list(self.law.crimes.values().map(|d| (&d.id, d.name.as_str()))),
            "properties": self.property.defs.values().map(|d| json!({"id": d.id, "name": d.name, "position": d.position})).collect::<Vec<_>>(),
            "contacts": list(self.phone.contacts.values().map(|d| (&d.id, d.name.as_str()))),
            "activities": self.activities.defs.values().map(|d| json!({"id": d.id, "name": d.name, "position": d.start.or(d.pickup)})).collect::<Vec<_>>(),
            "interactions": self.interact.defs.values().map(|d| json!({"id": d.id, "name": d.prompt, "position": d.position, "actor": d.actor})).collect::<Vec<_>>(),
            "missions": list(self.missions.defs.values().map(|d| (&d.id, d.title.as_str()))),
            "skills": list(self.progression.config.skills.values().map(|d| (&d.id, d.name.as_str()))),
            "vars": self.vars,
            "speakers": speakers,
            "moods": moods,
            "voices": voices,
        })
    }

    /// Ids every kind of definition uses, for the validator's "unknown id" checks.
    pub fn known_ids(&self) -> KnownIds {
        KnownIds {
            items: self.inventory.defs.keys().cloned().collect(),
            factions: self.reputation.factions.keys().cloned().collect(),
            crimes: self.law.crimes.keys().cloned().collect(),
            weapons: self.combat.weapons.keys().cloned().collect(),
            properties: self.property.defs.keys().cloned().collect(),
            contacts: self.phone.contacts.keys().cloned().collect(),
            activities: self.activities.defs.keys().cloned().collect(),
            missions: self.missions.defs.keys().cloned().collect(),
            shops: self.economy.shops.keys().cloned().collect(),
        }
    }
}

/// A parameter of a gameplay operation (becomes a tool parameter).
#[derive(Clone, Copy, Debug)]
pub struct OpParam {
    pub name: &'static str,
    /// num, int, str, bool, arr, obj, vec3 or any.
    pub ty: &'static str,
    pub required: bool,
    pub doc: &'static str,
}

/// An operation a system offers to agents (as a tool of the same name) and scripts (`game(op, map)`).
#[derive(Clone, Debug)]
pub struct OpSpec {
    /// Unique across systems, prefixed by the system: `shop_buy`, `wanted_set`...
    pub name: &'static str,
    pub doc: &'static str,
    pub params: &'static [OpParam],
    /// Shape of the result, for the tool reference.
    pub returns: &'static str,
}

pub const fn p(name: &'static str, ty: &'static str, required: bool, doc: &'static str) -> OpParam {
    OpParam { name, ty, required, doc }
}

/// Systems that offer operations, in the order the reference lists them.
type OpsFn = fn() -> Vec<OpSpec>;
type CallFn = fn(&mut Gameplay, &str, &Value, &WorldView, &mut Out) -> Result<Value, String>;
const SYSTEMS: &[(&str, OpsFn, CallFn)] = &[
    ("inventory", inventory::ops, inventory::call),
    ("economy", economy::ops, economy::call),
    ("property", property::ops, property::call),
    ("progression", progression::ops, progression::call),
    ("reputation", reputation::ops, reputation::call),
    ("law", law::ops, law::call),
    ("stealth", stealth::ops, stealth::call),
    ("combat", combat::ops, combat::call),
    ("interact", interact::ops, interact::call),
    ("phone", phone::ops, phone::call),
    ("activities", activities::ops, activities::call),
];

/// Every operation of every system, with the system's name.
pub fn all_ops() -> Vec<(&'static str, OpSpec)> {
    SYSTEMS.iter().flat_map(|(sys, ops, _)| ops().into_iter().map(move |o| (*sys, o))).collect()
}

impl Gameplay {
    /// Run a system operation by name (what the tools and `game(op, map)` call).
    pub fn call_op(&mut self, op: &str, params: &Value, view: &WorldView, out: &mut Out) -> Result<Value, String> {
        for (_, ops, call) in SYSTEMS {
            if ops().iter().any(|o| o.name == op) {
                let r = call(self, op, params, view, out);
                self.flush_mission_ops(view, out);
                return r;
            }
        }
        Err(format!("no gameplay operation '{op}'"))
    }
}

pub const DEFINE_KEYS: &[&str] = &[
    "vars", "items", "shops", "money", "properties", "progression", "factions", "crimes", "law", "stealth", "weapons", "combat",
    "interactions", "contacts", "activities", "missions", "inventory", "economy",
];

#[derive(Default, Debug, Clone)]
pub struct KnownIds {
    pub items: std::collections::BTreeSet<String>,
    pub factions: std::collections::BTreeSet<String>,
    pub crimes: std::collections::BTreeSet<String>,
    pub weapons: std::collections::BTreeSet<String>,
    pub properties: std::collections::BTreeSet<String>,
    pub contacts: std::collections::BTreeSet<String>,
    pub activities: std::collections::BTreeSet<String>,
    pub missions: std::collections::BTreeSet<String>,
    pub shops: std::collections::BTreeSet<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// docs/GAMEPLAY.md lists every operation with the text agents see (print the rows with
    /// `cargo test gameplay_docs -- --nocapture`).
    #[test]
    fn gameplay_docs_list_every_operation() {
        let md = include_str!("../../docs/GAMEPLAY.md");
        let missing: Vec<String> = all_ops().iter().map(|(_, o)| format!("| `{}` | {} |", o.name, o.doc)).filter(|r| !md.contains(r.as_str())).collect();
        assert!(missing.is_empty(), "docs/GAMEPLAY.md: update these rows\n{}", missing.join("\n"));
    }

    #[test]
    fn actions_parse_from_json() {
        let a: Vec<Action> = serde_json::from_value(json!([
            {"do": "set", "var": "met_ruth", "value": true},
            {"do": "give_item", "item": "keycard"},
            {"do": "money", "amount": -50},
            {"do": "if", "if": {"flag": "met_ruth"}, "then": [{"do": "toast", "text": "hi"}]},
            {"do": "tool", "method": "spawn_npc", "params": {"count": 2}}
        ]))
        .unwrap();
        assert_eq!(a.len(), 5);
        assert!(serde_json::from_value::<Action>(json!({"do": "give_itm", "item": "x"})).is_err());
    }

    #[test]
    fn vars_flags_and_if() {
        let mut g = Gameplay::default();
        let mut out = Out::default();
        let v = WorldView::empty();
        let acts: Vec<Action> = serde_json::from_value(json!([
            {"do": "set", "var": "trust", "value": 2},
            {"do": "add", "var": "trust", "amount": 3},
            {"do": "if", "if": {"var": "trust", "op": ">=", "value": 5}, "then": [{"do": "set", "var": "ally", "value": true}], "else": [{"do": "set", "var": "ally", "value": false}]}
        ]))
        .unwrap();
        g.run_actions(&acts, &v, &mut out);
        assert_eq!(g.num("trust"), 5.0);
        assert!(g.flag("ally"));
    }
}
