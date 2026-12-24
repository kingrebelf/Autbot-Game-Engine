//! Crimes, witnesses, the wanted level, police response, pursuit and search.
//!
//! How it plays:
//! 1. Something commits a crime (`{"do": "crime", "crime": "theft"}`, the `law_commit` operation,
//!    or entering a restricted zone). Actors tagged as witnesses (`civilian`, `witness`, `police`)
//!    within the crime's witness radius who can see the spot become witnesses.
//! 2. A police witness reports at once. A civilian reports after the crime's `report_delay`, unless
//!    they are gone by then (killed, scared off, out of the world): every pending report is tied to
//!    a witness id that must still be in the world view. Crimes that do not need a witness
//!    (`needs_witness: false`) are reported at once.
//! 3. A report adds the crime's heat. Heat crosses `thresholds` to raise the wanted level (0..5
//!    stars), never above the crime's `max_stars`. The police know where the crime happened.
//! 4. While wanted, police are dispatched (`spawn_npc` calls by star, see `response`), every police
//!    actor that sees the player (within `sight_range`, line of sight) updates the last known
//!    position, and when none sees the player the search starts: a circle around the last known
//!    position that grows with time. Staying outside it and unseen for `evade_seconds_per_star` x
//!    stars clears the wanted level; hiding inside it works too, at a quarter of the speed. When
//!    every officer is dead or gone, more are sent after three `dispatch_interval`s. Standing
//!    still next to an officer for `busted_seconds` gets the player busted (the engine glue takes
//!    the fine and every `illegal` item). `wanted_bribe` drops one star for `bribe_cost_per_star` x
//!    stars, taken from the player's money.
//! 5. At 0 stars heat slowly decays. Reported crimes move reputation: the crime's `faction` (default
//!    `police`) loses `anger` standing (default heat / 4) and each `reputation` axis moves.
//!
//! JSON: `crimes` (a list or an object keyed by id) and `law` (settings, all optional):
//!
//! ```json
//! {"crimes": [
//!   {"id": "smuggling", "name": "Smuggling", "heat": 25, "max_stars": 3, "witness_radius": 30,
//!    "report_delay": 6, "needs_witness": true, "fine": 1500, "faction": "police",
//!    "reputation": {"notoriety": 4}},
//!   {"id": "speeding", "heat": 3, "max_stars": 1, "police_only": true, "report_delay": 0}],
//!  "law": {
//!   "thresholds": [10, 35, 70, 120, 200],
//!   "response": [{"stars": 1, "units": 2, "profile": "runner"},
//!                {"stars": 4, "units": 8, "profile": "soldier", "vehicles": true, "helicopters": true}],
//!   "sight_range": 60, "evade_seconds_per_star": 10, "bribe_cost_per_star": 1000,
//!   "zones": [{"id": "army_base", "center": [800, 0, -200], "radius": 120, "crime": "trespass",
//!              "requires": {"item": "army_pass"}}]}}
//! ```
//!
//! If the game defines no crimes, a default catalog is used: trespass, theft, assault,
//! vehicle_theft, vandalism, armed_robbery, murder, cop_killing, hit_and_run, speeding,
//! reckless_driving, shots_fired, carrying_illegal. The first `crimes` definition replaces that catalog.
//!
//! Zones: entering one commits its crime once, unless `requires` holds (a pass, a uniform). Zone
//! conditions need the whole game state, so they are evaluated by [`law_tick`]; [`Law::tick`] on
//! its own treats them as unmet (and `true`/`false` constants as written).
//!
//! Events: `crime_committed`, `crime_reported`, `report_cancelled`, `wanted_changed`,
//! `police_dispatched`, `player_spotted`, `search_started`, `wanted_cleared` (reason: evaded,
//! busted, bribe, set), `busted`, `wanted_bribed`, `law_error`.

use super::cond::Node;
use super::reputation::{entries_by_id, merge_config, num_param, str_param, vec3_param};
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_WANTED: u8 = 5;

/// How fast the police lose a player who hides inside the search circle, compared with outside it.
const HIDING_SPEED: f64 = 0.25;

/// One kind of crime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CrimeDef {
    pub id: String,
    pub name: String,
    /// Heat points a report adds (how serious the crime is).
    #[serde(alias = "severity")]
    pub heat: f64,
    /// The most stars this crime can raise the wanted level to on its own.
    pub max_stars: u8,
    /// Metres around the crime in which actors can witness it.
    pub witness_radius: f64,
    /// Seconds a civilian witness takes to call the police.
    pub report_delay: f64,
    /// False: the crime is reported at once, seen or not (killing a police officer).
    pub needs_witness: bool,
    /// Only police actors count as witnesses (speeding, carrying illegal weapons).
    pub police_only: bool,
    /// Money a bust costs for this crime (added up while wanted).
    pub fine: i64,
    /// Faction the crime angers when reported ("" for none).
    pub faction: String,
    /// Standing the faction loses (default heat / 4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anger: Option<f64>,
    /// Reputation axis changes when reported, e.g. {"notoriety": 3}.
    pub reputation: BTreeMap<String, f64>,
}

impl Default for CrimeDef {
    fn default() -> Self {
        CrimeDef {
            id: String::new(),
            name: String::new(),
            heat: 10.0,
            max_stars: 2,
            witness_radius: 30.0,
            report_delay: 8.0,
            needs_witness: true,
            police_only: false,
            fine: 250,
            faction: "police".into(),
            anger: None,
            reputation: BTreeMap::new(),
        }
    }
}

/// The catalog used when the game defines no crimes.
pub fn default_crimes() -> BTreeMap<String, CrimeDef> {
    #[allow(clippy::too_many_arguments)]
    fn c(id: &str, name: &str, heat: f64, max: u8, radius: f64, delay: f64, police_only: bool, fine: i64, notoriety: f64) -> (String, CrimeDef) {
        let mut reputation = BTreeMap::new();
        if notoriety != 0.0 {
            reputation.insert("notoriety".to_string(), notoriety);
        }
        let d = CrimeDef { id: id.into(), name: name.into(), heat, max_stars: max, witness_radius: radius, report_delay: delay, police_only, fine, reputation, ..CrimeDef::default() };
        (id.to_string(), d)
    }
    let mut m: BTreeMap<String, CrimeDef> = [
        c("trespass", "Trespassing", 4.0, 1, 20.0, 6.0, false, 100, 0.0),
        c("theft", "Theft", 8.0, 2, 20.0, 8.0, false, 250, 0.0),
        c("assault", "Assault", 15.0, 2, 30.0, 6.0, false, 500, 2.0),
        c("vehicle_theft", "Vehicle theft", 15.0, 2, 25.0, 8.0, false, 750, 1.0),
        c("vandalism", "Vandalism", 6.0, 1, 25.0, 8.0, false, 200, 0.0),
        c("armed_robbery", "Armed robbery", 40.0, 3, 40.0, 5.0, false, 2000, 5.0),
        c("murder", "Murder", 50.0, 4, 50.0, 4.0, false, 5000, 8.0),
        c("cop_killing", "Killing a police officer", 120.0, 5, 60.0, 2.0, false, 10000, 15.0),
        c("hit_and_run", "Hit and run", 20.0, 2, 35.0, 6.0, false, 1000, 2.0),
        c("speeding", "Speeding", 3.0, 1, 40.0, 0.0, true, 100, 0.0),
        c("reckless_driving", "Reckless driving", 8.0, 1, 40.0, 0.0, true, 300, 0.0),
        c("shots_fired", "Shots fired", 6.0, 1, 60.0, 5.0, false, 200, 0.0),
        c("carrying_illegal", "Carrying an illegal weapon", 10.0, 2, 15.0, 0.0, true, 500, 0.0),
    ]
    .into_iter()
    .collect();
    if let Some(k) = m.get_mut("cop_killing") {
        k.needs_witness = false;
    }
    m
}

/// Police sent at a star level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub stars: u8,
    pub units: u32,
    /// NPC profile for `spawn_npc` ("runner", "soldier"...).
    #[serde(default = "runner")]
    pub profile: String,
    #[serde(default)]
    pub vehicles: bool,
    #[serde(default)]
    pub helicopters: bool,
}

fn runner() -> String {
    "runner".into()
}

/// A restricted area: entering it commits `crime` once, unless `requires` holds.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub center: [f64; 3],
    pub radius: f64,
    #[serde(default = "trespass")]
    pub crime: String,
    /// The player may be here while this holds (a pass item, a uniform, a mission flag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
}

fn trespass() -> String {
    "trespass".into()
}

/// Law settings (the `law` key).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LawConfig {
    /// Heat needed for 1..5 stars (5 rising numbers).
    pub thresholds: Vec<f64>,
    /// Police sent per star level (the row with the highest `stars` at or below the level is used).
    pub response: Vec<Response>,
    /// Seconds between two dispatches.
    pub dispatch_interval: f64,
    /// Metres a police officer can see the player from.
    pub sight_range: f64,
    pub eye_height: f64,
    /// Search circle: base radius + per star, growing by `search_growth` m/s up to `search_max_radius`.
    pub search_radius: f64,
    pub search_radius_per_star: f64,
    pub search_growth: f64,
    pub search_max_radius: f64,
    /// Seconds outside the search circle, unseen, per star, to lose the police.
    pub evade_seconds_per_star: f64,
    /// Heat lost per second at 0 stars.
    pub heat_decay: f64,
    pub busted_radius: f64,
    pub busted_speed: f64,
    pub busted_seconds: f64,
    pub busted_fine_per_star: i64,
    pub bribe_cost_per_star: i64,
    /// Actors with any of these tags can witness crimes.
    pub witness_tags: Vec<String>,
    /// Actors with any of these tags are police.
    pub police_tags: Vec<String>,
    pub zones: Vec<Zone>,
}

impl Default for LawConfig {
    fn default() -> Self {
        let r = |stars, units, profile: &str, vehicles, helicopters| Response { stars, units, profile: profile.into(), vehicles, helicopters };
        LawConfig {
            thresholds: vec![10.0, 35.0, 70.0, 120.0, 200.0],
            response: vec![
                r(1, 2, "runner", false, false),
                r(2, 4, "runner", true, false),
                r(3, 6, "soldier", true, false),
                r(4, 8, "soldier", true, true),
                r(5, 12, "soldier", true, true),
            ],
            dispatch_interval: 10.0,
            sight_range: 60.0,
            eye_height: 1.6,
            search_radius: 40.0,
            search_radius_per_star: 15.0,
            search_growth: 1.5,
            search_max_radius: 300.0,
            evade_seconds_per_star: 10.0,
            heat_decay: 1.0,
            busted_radius: 2.5,
            busted_speed: 1.0,
            busted_seconds: 3.0,
            busted_fine_per_star: 250,
            bribe_cost_per_star: 1000,
            witness_tags: vec!["civilian".into(), "witness".into(), "police".into()],
            police_tags: vec!["police".into()],
            zones: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Not wanted.
    #[default]
    Calm,
    /// Police can see the player.
    Pursuit,
    /// Police lost sight and search around the last known position.
    Search,
}

/// A civilian on their way to call the police.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingReport {
    pub witness: u32,
    pub crime: String,
    pub position: [f64; 3],
    /// Law clock time the report goes in.
    pub due: f64,
    /// Crimes seen by several witnesses are reported once.
    pub incident: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Law {
    pub crimes: BTreeMap<String, CrimeDef>,
    pub wanted: u8,
    pub config: LawConfig,
    /// True once the game defined its own crimes (the default catalog is then gone).
    pub custom_crimes: bool,
    pub heat: f64,
    /// Seconds of law time (advances with `tick`).
    pub clock: f64,
    pub pending: Vec<PendingReport>,
    /// Reputation changes waiting for the next tick: (faction id or axis, amount).
    pub rep_queue: Vec<(String, f64)>,
    pub phase: Phase,
    pub last_known: Option<[f64; 3]>,
    /// A police actor saw the player last frame.
    pub seen: bool,
    pub unseen_time: f64,
    pub evade_time: f64,
    pub search_radius: f64,
    pub busted_time: f64,
    /// Fines of crimes reported since the player became wanted.
    pub fines: i64,
    pub last_dispatch: Option<f64>,
    pub dispatch_pending: bool,
    pub incidents: u64,
    /// Seconds wanted with no officer left in the world; the station then sends more.
    pub alone_time: f64,
    pub zones_inside: BTreeSet<String>,
    /// Zone `requires` results from the last [`law_tick`].
    #[serde(skip)]
    pub zone_allowed: BTreeMap<String, bool>,
}

impl Default for Law {
    fn default() -> Self {
        Law {
            crimes: default_crimes(),
            wanted: 0,
            config: LawConfig::default(),
            custom_crimes: false,
            heat: 0.0,
            clock: 0.0,
            pending: vec![],
            rep_queue: vec![],
            phase: Phase::Calm,
            last_known: None,
            seen: false,
            unseen_time: 0.0,
            evade_time: 0.0,
            search_radius: 0.0,
            busted_time: 0.0,
            fines: 0,
            last_dispatch: None,
            dispatch_pending: false,
            incidents: 0,
            alone_time: 0.0,
            zones_inside: BTreeSet::new(),
            zone_allowed: BTreeMap::new(),
        }
    }
}

fn has_any(a: &ActorView, tags: &[String]) -> bool {
    a.tags.iter().any(|t| tags.contains(t))
}

fn up(p: [f64; 3], h: f64) -> [f64; 3] {
    [p[0], p[1] + h, p[2]]
}

impl Law {
    /// Add or replace crimes (a list or an object keyed by id). The first call replaces the
    /// default catalog.
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let mut new = BTreeMap::new();
        for (id, raw) in entries_by_id(v, "crime")? {
            let d: CrimeDef = serde_json::from_value(raw).map_err(|e| format!("crime '{id}': {e}"))?;
            if d.max_stars > MAX_WANTED {
                return Err(format!("crime '{id}': max_stars {} is above {MAX_WANTED}", d.max_stars));
            }
            for (k, x) in [("heat", d.heat), ("witness_radius", d.witness_radius), ("report_delay", d.report_delay)] {
                if !(x.is_finite() && x >= 0.0) {
                    return Err(format!("crime '{id}': {k} must be 0 or more, got {x}"));
                }
            }
            if d.fine < 0 {
                return Err(format!("crime '{id}': fine must be 0 or more"));
            }
            if !d.faction.is_empty() {
                check_id("faction", &d.faction).map_err(|e| format!("crime '{id}': {e}"))?;
            }
            new.insert(id, d);
        }
        if !self.custom_crimes {
            self.crimes.clear();
            self.custom_crimes = true;
        }
        self.crimes.extend(new);
        Ok(())
    }

    /// Change settings; keys not given keep their value. `zones` may be a list or keyed by id.
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let mut patch = v.as_object().ok_or("law settings must be a JSON object")?.clone();
        if let Some(z) = patch.get("zones") {
            let list: Vec<Value> = entries_by_id(z, "zone")?.into_iter().map(|(_, v)| v).collect();
            patch.insert("zones".into(), Value::Array(list));
        }
        let cfg: LawConfig = merge_config(&self.config, &Value::Object(patch), "law")?;
        if cfg.thresholds.len() != MAX_WANTED as usize || cfg.thresholds.windows(2).any(|w| w[0] >= w[1]) || cfg.thresholds.iter().any(|t| !(*t > 0.0)) {
            return Err(format!("law thresholds must be {MAX_WANTED} rising heat values above 0, like [10, 35, 70, 120, 200], got {:?}", cfg.thresholds));
        }
        for r in &cfg.response {
            if r.stars == 0 || r.stars > MAX_WANTED {
                return Err(format!("law response: stars must be 1..{MAX_WANTED}, got {}", r.stars));
            }
            if r.units > 64 {
                return Err(format!("law response for {} stars: at most 64 units, got {}", r.stars, r.units));
            }
        }
        for z in &cfg.zones {
            if !(z.radius > 0.0) {
                return Err(format!("law zone '{}': radius must be above 0", z.id));
            }
            if !self.crimes.contains_key(&z.crime) {
                return Err(format!("law zone '{}' crime '{}': no such crime (crimes: {})", z.id, z.crime, self.crime_names()));
            }
        }
        let positive = [
            ("dispatch_interval", cfg.dispatch_interval),
            ("sight_range", cfg.sight_range),
            ("search_radius", cfg.search_radius),
            ("search_max_radius", cfg.search_max_radius),
            ("evade_seconds_per_star", cfg.evade_seconds_per_star),
            ("busted_seconds", cfg.busted_seconds),
        ];
        for (k, x) in positive {
            if !(x.is_finite() && x >= 0.0) {
                return Err(format!("law {k} must be 0 or more, got {x}"));
            }
        }
        self.config = cfg;
        Ok(())
    }

    fn crime_names(&self) -> String {
        self.crimes.keys().cloned().collect::<Vec<_>>().join(", ")
    }

    pub fn wanted_level(&self) -> u8 {
        self.wanted
    }

    fn threshold(&self, level: u8) -> f64 {
        if level == 0 { 0.0 } else { self.config.thresholds.get(level as usize - 1).copied().unwrap_or(0.0) }
    }

    fn stars_for(&self, heat: f64) -> u8 {
        (self.config.thresholds.iter().filter(|t| heat >= **t).count() as u8).min(MAX_WANTED)
    }

    /// Set the wanted level directly (0 clears it). The police take the player's position as the
    /// last known one.
    pub fn set_wanted(&mut self, l: u8, v: &WorldView, o: &mut Out) {
        let l = l.min(MAX_WANTED);
        if l > 0 && (self.wanted == 0 || self.last_known.is_none()) {
            self.last_known = Some(v.player_pos);
        }
        self.set_level(l, "set", v.player_pos, o);
    }

    fn set_level(&mut self, new: u8, reason: &str, pos: [f64; 3], o: &mut Out) {
        let old = self.wanted;
        if new == old {
            return;
        }
        if new == 0 {
            self.clear(reason, o);
            return;
        }
        self.wanted = new;
        if new > old {
            self.heat = self.heat.max(self.threshold(new));
            if old == 0 {
                self.phase = Phase::Pursuit;
                self.seen = false;
                if self.last_known.is_none() {
                    self.last_known = Some(pos);
                }
            }
            self.unseen_time = 0.0;
            self.evade_time = 0.0;
            self.dispatch_pending = true;
        } else {
            self.heat = self.heat.min(self.threshold(new));
        }
        self.search_radius = self.base_search_radius();
        o.event("wanted_changed", json!({"old": old, "wanted": new, "reason": reason}));
        self.try_dispatch(o);
    }

    fn clear(&mut self, reason: &str, o: &mut Out) {
        let old = self.wanted;
        self.wanted = 0;
        self.heat = 0.0;
        self.phase = Phase::Calm;
        self.last_known = None;
        self.seen = false;
        self.unseen_time = 0.0;
        self.evade_time = 0.0;
        self.busted_time = 0.0;
        self.search_radius = 0.0;
        self.fines = 0;
        self.dispatch_pending = false;
        if old > 0 {
            o.event("wanted_changed", json!({"old": old, "wanted": 0, "reason": reason}));
            o.event("wanted_cleared", json!({"old": old, "reason": reason}));
        }
    }

    /// The police give up at once and drop what was reported to them (the player died).
    pub fn stand_down(&mut self, reason: &str, o: &mut Out) {
        self.pending.clear();
        self.clear(reason, o);
    }

    fn base_search_radius(&self) -> f64 {
        (self.config.search_radius + self.config.search_radius_per_star * self.wanted as f64).min(self.config.search_max_radius.max(self.config.search_radius))
    }

    fn try_dispatch(&mut self, o: &mut Out) {
        if !self.dispatch_pending || self.wanted == 0 {
            return;
        }
        if let Some(t) = self.last_dispatch {
            if self.clock - t < self.config.dispatch_interval {
                return;
            }
        }
        self.dispatch_pending = false;
        self.last_dispatch = Some(self.clock);
        let Some(r) = self.config.response.iter().filter(|r| r.stars <= self.wanted).max_by_key(|r| r.stars).cloned() else { return };
        if r.units == 0 {
            return;
        }
        let target = self.last_known.unwrap_or([0.0; 3]);
        // they come from some way off (not out of thin air beside the player), another side each time
        let angle = self.incidents as f64 * 2.399 + self.clock;
        let far = (self.config.sight_range * 0.9).clamp(30.0, 120.0);
        let mut npc = json!({
            "count": r.units, "profile": r.profile, "tags": ["police", "wanted_response"],
            "at": [target[0] + angle.sin() * far, target[2] + angle.cos() * far], "spread": 8,
        });
        if self.seen {
            npc["follow"] = json!("player");
        } else {
            npc["goto"] = json!([target[0], target[2]]);
        }
        o.effect(Effect::Call { method: "spawn_npc".into(), params: npc });
        o.event(
            "police_dispatched",
            json!({"stars": self.wanted, "units": r.units, "profile": r.profile, "vehicles": r.vehicles, "helicopters": r.helicopters, "target": target}),
        );
    }

    /// The police received a report of this crime.
    fn report(&mut self, crime: &str, pos: [f64; 3], by: &str, witness: Option<u32>, o: &mut Out) {
        let Some(d) = self.crimes.get(crime).cloned() else { return };
        // a crime cannot push the heat past what it alone may lead to: a hundred thefts do not make
        // the next small thing a manhunt
        let cap = match d.max_stars {
            m if m >= MAX_WANTED => self.threshold(MAX_WANTED) * 1.5,
            m => self.threshold(m + 1) * 0.99,
        };
        self.heat = self.heat.max((self.heat + d.heat).min(cap));
        o.event("crime_reported", json!({"crime": crime, "position": pos, "by": by, "witness": witness, "heat": self.heat}));
        if !d.faction.is_empty() {
            let anger = d.anger.unwrap_or(d.heat / 4.0);
            if anger != 0.0 {
                self.rep_queue.push((d.faction.clone(), -anger));
            }
        }
        for (axis, amount) in &d.reputation {
            self.rep_queue.push((axis.clone(), *amount));
        }
        if self.rep_queue.len() > 256 {
            let extra = self.rep_queue.len() - 256;
            self.rep_queue.drain(..extra);
        }
        self.fines = self.fines.saturating_add(d.fine);
        self.last_known = Some(pos);
        if self.wanted > 0 {
            self.unseen_time = 0.0;
            self.evade_time = 0.0;
        }
        let target = self.stars_for(self.heat).min(d.max_stars);
        if target > self.wanted {
            self.set_level(target, "crime", pos, o);
        }
    }

    /// A crime happens at `p`. Witnesses are found now; police witnesses report at once and
    /// civilians after the crime's delay. `w: true` means it was seen even without line of sight
    /// (and reported by an unnamed witness if nobody is around).
    pub fn commit(&mut self, c: &str, p: [f64; 3], w: bool, v: &WorldView, o: &mut Out) -> Result<(), String> {
        let d = self.crimes.get(c).cloned().ok_or_else(|| format!("no such crime '{c}' (crimes: {})", self.crime_names()))?;
        self.incidents += 1;
        let incident = self.incidents;
        let mut police = vec![];
        let mut civilians = vec![];
        let target = up(p, 1.0);
        for a in v.actors {
            if !has_any(a, &self.config.witness_tags) && !has_any(a, &self.config.police_tags) {
                continue;
            }
            let is_police = has_any(a, &self.config.police_tags);
            if d.police_only && !is_police {
                continue;
            }
            if dist(a.pos, p) > d.witness_radius {
                continue;
            }
            if !w && !v.can_see(up(a.pos, self.config.eye_height), target) {
                continue;
            }
            if is_police { police.push(a.id) } else { civilians.push(a.id) }
        }
        o.event("crime_committed", json!({"crime": c, "position": p, "police_witnesses": police, "witnesses": civilians}));
        if let Some(&cop) = police.first() {
            self.report(c, p, "police", Some(cop), o);
        } else if !d.needs_witness {
            self.report(c, p, "automatic", None, o);
        } else if !civilians.is_empty() {
            if d.report_delay <= 0.0 {
                self.report(c, p, "civilian", Some(civilians[0]), o);
            } else {
                for id in civilians.into_iter().take(16) {
                    self.pending.push(PendingReport { witness: id, crime: c.to_string(), position: p, due: self.clock + d.report_delay, incident });
                }
                if self.pending.len() > 128 {
                    let extra = self.pending.len() - 128;
                    self.pending.drain(..extra);
                }
            }
        } else if w {
            self.report(c, p, "anonymous", None, o);
        }
        Ok(())
    }

    /// Apply the reputation changes reported crimes queued (factions by id, otherwise axes).
    pub fn apply_reputation(&mut self, r: &mut super::reputation::Reputation, o: &mut Out) {
        for (target, amount) in std::mem::take(&mut self.rep_queue) {
            if r.factions.contains_key(&target) {
                let _ = r.change_faction(&target, amount, o);
            } else {
                r.change(&target, amount, o);
            }
        }
    }

    /// Drop one star for a price (`bribe_cost_per_star` x current stars). Returns the cost, which
    /// the `wanted_bribe` operation takes from the player.
    pub fn bribe(&mut self, v: &WorldView, o: &mut Out) -> Result<i64, String> {
        if self.wanted == 0 {
            return Err("the player is not wanted".into());
        }
        let cost = self.config.bribe_cost_per_star.saturating_mul(self.wanted as i64);
        let to = self.wanted - 1;
        self.set_level(to, "bribe", v.player_pos, o);
        o.event("wanted_bribed", json!({"cost": cost, "wanted": to}));
        Ok(cost)
    }

    pub fn tick(&mut self, dt: f64, v: &WorldView, r: &mut super::reputation::Reputation, o: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.clock += dt;
        self.tick_reports(v, o);
        self.tick_zones(v, o);
        if self.wanted > 0 {
            self.tick_wanted(dt, v, o);
        } else {
            self.heat = (self.heat - self.config.heat_decay * dt).max(0.0);
            self.busted_time = 0.0;
        }
        self.apply_reputation(r, o);
    }

    fn tick_reports(&mut self, v: &WorldView, o: &mut Out) {
        if self.pending.is_empty() {
            return;
        }
        let mut reported: Vec<u64> = vec![];
        let mut due: Vec<PendingReport> = vec![];
        let clock = self.clock;
        self.pending.retain(|p| {
            if !v.actors.iter().any(|a| a.id == p.witness) {
                o.event("report_cancelled", json!({"witness": p.witness, "crime": p.crime}));
                return false;
            }
            if clock >= p.due {
                due.push(p.clone());
                return false;
            }
            true
        });
        for p in due {
            if reported.contains(&p.incident) {
                continue;
            }
            reported.push(p.incident);
            self.report(&p.crime, p.position, "civilian", Some(p.witness), o);
        }
        if !reported.is_empty() {
            self.pending.retain(|p| !reported.contains(&p.incident));
        }
    }

    fn tick_zones(&mut self, v: &WorldView, o: &mut Out) {
        if self.config.zones.is_empty() {
            return;
        }
        let mut crimes = vec![];
        for z in &self.config.zones {
            let inside = dist2d(z.center, v.player_pos) <= z.radius;
            if inside && !self.zones_inside.contains(&z.id) {
                self.zones_inside.insert(z.id.clone());
                let allowed = match &z.requires {
                    None => false,
                    Some(c) => match (&c.node, self.zone_allowed.get(&z.id)) {
                        (_, Some(b)) => *b,
                        (Node::Const(b), None) => *b,
                        _ => false,
                    },
                };
                if !allowed {
                    crimes.push((z.id.clone(), z.crime.clone()));
                }
            } else if !inside {
                self.zones_inside.remove(&z.id);
            }
        }
        for (zone, crime) in crimes {
            if let Err(e) = self.commit(&crime, v.player_pos, false, v, o) {
                o.event("law_error", json!({"zone": zone, "error": e}));
            }
        }
    }

    fn tick_wanted(&mut self, dt: f64, v: &WorldView, o: &mut Out) {
        let cfg = &self.config;
        let target = up(v.player_pos, 1.0);
        let mut seen_by = None;
        let mut cop_close = false;
        let mut officers = false;
        for a in v.actors {
            if !has_any(a, &cfg.police_tags) {
                continue;
            }
            officers = true;
            let d = dist(a.pos, v.player_pos);
            if d <= cfg.busted_radius {
                cop_close = true;
            }
            if seen_by.is_none() && d <= cfg.sight_range && v.can_see(up(a.pos, cfg.eye_height), target) {
                seen_by = Some(a.id);
            }
        }
        // every officer sent is dead or gone: more come after a while
        if officers {
            self.alone_time = 0.0;
        } else {
            self.alone_time += dt;
            if self.alone_time >= self.config.dispatch_interval.max(1.0) * 3.0 {
                self.alone_time = 0.0;
                self.dispatch_pending = true;
            }
        }
        // busted: an officer next to a player who has stopped
        if cop_close && v.player_speed < cfg.busted_speed {
            self.busted_time += dt;
            if self.busted_time >= cfg.busted_seconds {
                let fine = self.fines.saturating_add(cfg.busted_fine_per_star.saturating_mul(self.wanted as i64));
                o.event("busted", json!({"fine": fine, "stars": self.wanted, "position": v.player_pos}));
                self.clear("busted", o);
                return;
            }
        } else {
            self.busted_time = 0.0;
        }
        if let Some(id) = seen_by {
            self.last_known = Some(v.player_pos);
            if !self.seen {
                o.event("player_spotted", json!({"actor": id, "position": v.player_pos, "stars": self.wanted}));
            }
            self.seen = true;
            self.phase = Phase::Pursuit;
            self.unseen_time = 0.0;
            self.evade_time = 0.0;
            self.search_radius = self.base_search_radius();
        } else {
            let lk = *self.last_known.get_or_insert(v.player_pos);
            if self.phase != Phase::Search {
                self.phase = Phase::Search;
                self.unseen_time = 0.0;
                self.evade_time = 0.0;
                self.search_radius = self.base_search_radius();
                o.event("search_started", json!({"position": lk, "radius": self.search_radius, "stars": self.wanted}));
            }
            self.seen = false;
            self.unseen_time += dt;
            let max = self.config.search_max_radius.max(self.config.search_radius);
            self.search_radius = (self.base_search_radius() + self.config.search_growth * self.unseen_time).min(max);
            if dist2d(v.player_pos, lk) > self.search_radius {
                self.evade_time += dt;
            } else {
                // hiding inside the circle works too, but takes much longer than getting away
                self.evade_time += dt * HIDING_SPEED;
            }
            if self.evade_time >= self.config.evade_seconds_per_star * self.wanted as f64 {
                self.clear("evaded", o);
                return;
            }
        }
        self.try_dispatch(o);
    }

    pub fn summary(&self) -> Value {
        let evade_needed = self.config.evade_seconds_per_star * self.wanted as f64;
        json!({
            "wanted": self.wanted,
            "max_wanted": MAX_WANTED,
            "heat": self.heat,
            "phase": self.phase,
            "last_known": self.last_known,
            "search_radius": if self.phase == Phase::Search { self.search_radius } else { 0.0 },
            "evade_progress": if self.wanted > 0 && evade_needed > 0.0 { (self.evade_time / evade_needed).min(1.0) } else { 0.0 },
            "pending_reports": self.pending.len(),
            "fines": self.fines,
            "bribe_cost": self.config.bribe_cost_per_star.saturating_mul(self.wanted as i64),
        })
    }
}

/// One frame of the law with zone conditions evaluated against the whole game state. Prefer this
/// to calling [`Law::tick`] directly.
pub fn law_tick(g: &mut Gameplay, dt: f64, view: &WorldView, out: &mut Out) {
    let mut allowed = BTreeMap::new();
    for z in &g.law.config.zones {
        if let Some(c) = &z.requires {
            allowed.insert(z.id.clone(), c.eval(g, view));
        }
    }
    g.law.zone_allowed = allowed;
    g.law.tick(dt, view, &mut g.reputation, out);
}

/// `const` parameter lists for op specs (`p` is a const fn, so this keeps them `'static`).
macro_rules! params {
    ($($e:expr),* $(,)?) => {{
        const P: &[OpParam] = &[$($e),*];
        P
    }};
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec {
            name: "law_state",
            doc: "The wanted level, heat, pursuit phase (calm, pursuit, search), last known position, search radius and pending witness reports.",
            params: &[],
            returns: "{wanted, max_wanted, heat, phase, last_known, search_radius, evade_progress, pending_reports, fines, bribe_cost}",
        },
        OpSpec { name: "law_crimes", doc: "The crime catalog: heat, max stars, witness radius, report delay, fine and reputation effects of each crime.", params: &[], returns: "{crimes: {id: CrimeDef}}" },
        OpSpec {
            name: "law_commit",
            doc: "Commit a crime at a position (the player's by default). Witnesses nearby may report it, raising the wanted level.",
            params: params![
                p("crime", "str", true, "Crime id, e.g. theft"),
                p("position", "vec3", false, "Where it happened (default: the player)"),
                p("witnessed", "bool", false, "Seen even without line of sight; reported even if nobody is near")
            ],
            returns: "{crime, wanted, heat, pending_reports}",
        },
        OpSpec { name: "law_define_crimes", doc: "Add or replace crimes (list or object keyed by id). The first definition replaces the default catalog.", params: params![p("crimes", "any", true, "Crime definitions")], returns: "{crimes: [id]}" },
        OpSpec { name: "law_configure", doc: "Change law settings such as thresholds, police response, search and evade times, bribe cost or restricted zones. Keys not given are kept.", params: params![p("settings", "obj", true, "Settings as in the game's law key")], returns: "{ok: true}" },
        OpSpec { name: "wanted_set", doc: "Set the wanted level directly, 0 to 5 stars (0 clears it).", params: params![p("level", "int", true, "Stars, 0..5")], returns: "{wanted}" },
        OpSpec { name: "wanted_bribe", doc: "Pay off the police to drop one star. Costs the bribe cost per star x current stars, taken from the player's money; refused when they cannot pay.", params: &[], returns: "{cost, wanted}" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, params: &Value, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    match op {
        "law_state" => Ok(g.law.summary()),
        "law_crimes" => Ok(json!({"crimes": g.law.crimes})),
        "law_commit" => {
            let crime = str_param(params, "crime")?;
            let pos = vec3_param(params, "position")?.unwrap_or(view.player_pos);
            let witnessed = params.get("witnessed").and_then(|x| x.as_bool()).unwrap_or(false);
            g.commit_crime(crime, pos, witnessed, view, out)?;
            g.law.apply_reputation(&mut g.reputation, out);
            Ok(json!({"crime": crime, "wanted": g.law.wanted, "heat": g.law.heat, "pending_reports": g.law.pending.len()}))
        }
        "law_define_crimes" => {
            g.law.define(params.get("crimes").ok_or("missing parameter 'crimes'")?)?;
            Ok(json!({"crimes": g.law.crimes.keys().collect::<Vec<_>>()}))
        }
        "law_configure" => {
            g.law.configure(params.get("settings").ok_or("missing parameter 'settings'")?)?;
            Ok(json!({"ok": true}))
        }
        "wanted_set" => {
            let l = num_param(params, "level")?;
            if !(0.0..=MAX_WANTED as f64).contains(&l) || l.fract() != 0.0 {
                return Err(format!("level must be a whole number 0..{MAX_WANTED}, got {l}"));
            }
            g.law.set_wanted(l as u8, view, out);
            Ok(json!({"wanted": g.law.wanted}))
        }
        "wanted_bribe" => {
            let cost = g.law.config.bribe_cost_per_star.saturating_mul(g.law.wanted as i64);
            if g.law.wanted > 0 && g.economy.money.saturating_add(g.economy.config.max_debt) < cost {
                return Err(format!("not enough money: a bribe costs ${cost}, have ${}", g.economy.money));
            }
            let cost = g.law.bribe(view, out)?;
            g.economy.add_money(-cost, "bribe", out)?;
            Ok(json!({"cost": cost, "wanted": g.law.wanted}))
        }
        _ => Err(format!("no law operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(id: u32, pos: [f64; 3], tags: &[&str]) -> ActorView {
        ActorView { id, pos, yaw: 0.0, tags: tags.iter().map(|s| s.to_string()).collect(), name: String::new() }
    }

    fn view<'a>(actors: &'a [ActorView], player: [f64; 3]) -> WorldView<'a> {
        let mut v = WorldView::empty();
        v.actors = actors;
        v.player_pos = player;
        v
    }

    fn has(out: &Out, kind: &str) -> bool {
        out.events.iter().any(|e| e.kind == kind)
    }

    #[test]
    fn default_catalog_and_define() {
        let mut l = Law::default();
        assert_eq!(l.crimes.len(), 13);
        assert!(l.crimes.contains_key("cop_killing") && l.crimes.contains_key("carrying_illegal"));
        l.define(&json!({"smuggling": {"heat": 25, "max_stars": 3}})).unwrap();
        assert_eq!(l.crimes.len(), 1, "first definition replaces the default catalog");
        l.define(&json!([{"id": "jaywalking", "severity": 1}])).unwrap();
        assert_eq!(l.crimes.len(), 2);
        assert_eq!(l.crimes["jaywalking"].heat, 1.0);
    }

    #[test]
    fn bad_input_errors() {
        let mut l = Law::default();
        let e = l.define(&json!([{"id": "x", "stars": 2}])).unwrap_err();
        assert!(e.contains("crime 'x'") && e.contains("stars"), "{e}");
        let e = l.define(&json!([{"id": "x", "max_stars": 9}])).unwrap_err();
        assert!(e.contains("max_stars"), "{e}");
        let e = l.configure(&json!({"thresholds": [5, 3]})).unwrap_err();
        assert!(e.contains("thresholds"), "{e}");
        let e = l.configure(&json!({"zones": [{"id": "base", "center": [0, 0, 0], "radius": 5, "crime": "tresspass"}]})).unwrap_err();
        assert!(e.contains("no such crime") && e.contains("trespass"), "{e}");
        let mut out = Out::default();
        let e = l.commit("thef", [0.0; 3], false, &WorldView::empty(), &mut out).unwrap_err();
        assert!(e.contains("no such crime 'thef'") && e.contains("theft"), "{e}");
        assert!(l.configure(&json!({"sight_rnage": 3})).unwrap_err().contains("sight_rnage"));
    }

    #[test]
    fn police_witness_reports_at_once_and_dispatches() {
        let mut l = Law::default();
        let actors = [actor(7, [5.0, 0.0, 0.0], &["police"])];
        let v = view(&actors, [0.0; 3]);
        let mut out = Out::default();
        l.commit("armed_robbery", [0.0; 3], false, &v, &mut out).unwrap();
        assert!(has(&out, "crime_committed") && has(&out, "crime_reported"));
        assert_eq!(l.wanted_level(), 2); // heat 40 crosses 35
        assert!(has(&out, "police_dispatched"));
        assert!(out.effects.iter().any(|e| matches!(e, Effect::Call { method, params } if method == "spawn_npc" && params["count"] == 4 && params["tags"][0] == "police")));
        // rate limited: a second rise right away does not dispatch again until the interval passes
        let mut out = Out::default();
        l.set_wanted(3, &v, &mut out);
        assert!(!has(&out, "police_dispatched"));
        let mut rep = super::super::reputation::Reputation::default();
        let mut out = Out::default();
        for _ in 0..11 {
            l.tick(1.0, &v, &mut rep, &mut out);
        }
        assert!(has(&out, "police_dispatched"));
        assert!(rep.get("notoriety") > 0.0, "reputation changes are applied in tick");
    }

    #[test]
    fn civilian_reports_after_delay_unless_gone() {
        let mut rep = super::super::reputation::Reputation::default();
        let mut l = Law::default();
        let civ = [actor(3, [4.0, 0.0, 0.0], &["civilian"])];
        let v = view(&civ, [0.0; 3]);
        let mut out = Out::default();
        l.commit("theft", [0.0; 3], false, &v, &mut out).unwrap();
        assert!(!has(&out, "crime_reported"));
        assert_eq!(l.pending.len(), 1);
        for _ in 0..9 {
            l.tick(1.0, &v, &mut rep, &mut out);
        }
        assert!(has(&out, "crime_reported"));
        assert_eq!(l.pending.len(), 0);
        // the witness is killed before calling: nothing reported
        let mut l = Law::default();
        let mut out = Out::default();
        l.commit("theft", [0.0; 3], false, &v, &mut out).unwrap();
        l.tick(1.0, &v, &mut rep, &mut out);
        let empty = view(&[], [0.0; 3]);
        l.tick(1.0, &empty, &mut rep, &mut out);
        assert!(has(&out, "report_cancelled"));
        assert!(!has(&out, "crime_reported"));
        // no line of sight: no witness
        let blind = |_: [f64; 3], _: [f64; 3]| false;
        let mut v2 = view(&civ, [0.0; 3]);
        v2.line_of_sight = Some(&blind);
        let mut l = Law::default();
        l.commit("theft", [0.0; 3], false, &v2, &mut out).unwrap();
        assert!(l.pending.is_empty());
    }

    #[test]
    fn search_and_evade() {
        let mut rep = super::super::reputation::Reputation::default();
        let mut l = Law::default();
        let cop = [actor(1, [10.0, 0.0, 0.0], &["police"])];
        let mut out = Out::default();
        let v = view(&cop, [0.0; 3]);
        l.set_wanted(1, &v, &mut out);
        l.tick(0.1, &v, &mut rep, &mut out);
        assert!(has(&out, "player_spotted"));
        assert_eq!(l.phase, Phase::Pursuit);
        // run far away where no police can see
        let far = view(&cop, [500.0, 0.0, 0.0]);
        let mut out = Out::default();
        l.tick(0.1, &far, &mut rep, &mut out);
        assert!(has(&out, "search_started"));
        assert_eq!(l.phase, Phase::Search);
        for _ in 0..120 {
            l.tick(0.1, &far, &mut rep, &mut out);
        }
        assert_eq!(l.wanted_level(), 0);
        let cleared = out.events.iter().find(|e| e.kind == "wanted_cleared").unwrap();
        assert_eq!(cleared.data["reason"], "evaded");
    }

    #[test]
    fn busted_bribe_and_heat_decay() {
        let mut rep = super::super::reputation::Reputation::default();
        let mut l = Law::default();
        let cop = [actor(1, [1.0, 0.0, 0.0], &["police"])];
        let v = view(&cop, [0.0; 3]);
        let mut out = Out::default();
        l.commit("assault", [0.0; 3], false, &v, &mut out).unwrap();
        assert_eq!(l.wanted_level(), 1);
        for _ in 0..31 {
            l.tick(0.1, &v, &mut rep, &mut out);
        }
        let b = out.events.iter().find(|e| e.kind == "busted").expect("busted");
        assert_eq!(b.data["fine"], 500 + 250);
        assert_eq!(l.wanted_level(), 0);
        // bribe
        let mut out = Out::default();
        l.set_wanted(3, &v, &mut out);
        assert_eq!(l.bribe(&v, &mut out).unwrap(), 3000);
        assert_eq!(l.wanted_level(), 2);
        l.set_wanted(0, &v, &mut out);
        assert!(l.bribe(&v, &mut out).is_err());
        // heat decays at 0 stars
        l.heat = 5.0;
        l.tick(2.0, &view(&[], [0.0; 3]), &mut rep, &mut out);
        assert_eq!(l.heat, 3.0);
    }

    #[test]
    fn zones_commit_once_on_entry() {
        let mut g = Gameplay::default();
        g.law.configure(&json!({"zones": {"base": {"center": [0, 0, 0], "radius": 10, "requires": {"flag": "pass"}}}})).unwrap();
        let mut out = Out::default();
        let outside = view(&[], [50.0, 0.0, 0.0]);
        let inside = view(&[], [1.0, 0.0, 0.0]);
        law_tick(&mut g, 0.1, &outside, &mut out);
        law_tick(&mut g, 0.1, &inside, &mut out);
        law_tick(&mut g, 0.1, &inside, &mut out);
        assert_eq!(out.events.iter().filter(|e| e.kind == "crime_committed").count(), 1);
        g.vars.insert("pass".into(), json!(true));
        law_tick(&mut g, 0.1, &outside, &mut out);
        law_tick(&mut g, 0.1, &inside, &mut out);
        assert_eq!(out.events.iter().filter(|e| e.kind == "crime_committed").count(), 1, "pass holder is allowed");
    }

    #[test]
    fn save_round_trip() {
        let mut l = Law::default();
        let civ = [actor(3, [4.0, 0.0, 0.0], &["civilian"])];
        let v = view(&civ, [0.0; 3]);
        let mut out = Out::default();
        l.commit("theft", [0.0; 3], false, &v, &mut out).unwrap();
        l.set_wanted(2, &v, &mut out);
        l.configure(&json!({"zones": [{"id": "z", "center": [1, 2, 3], "radius": 4, "requires": {"item": "pass"}}]})).unwrap();
        let val = serde_json::to_value(&l).unwrap();
        let back: Law = serde_json::from_value(val.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), val);
        assert_eq!(back.pending.len(), 1);
        assert_eq!(back.wanted_level(), 2);
        let old: Law = serde_json::from_value(json!({"wanted": 1})).unwrap();
        assert_eq!(old.crimes.len(), 13);
    }

    #[test]
    fn ops_dispatch() {
        let mut g = Gameplay::default();
        g.reputation.define(&json!([{"id": "police"}])).unwrap();
        let cop = [actor(1, [3.0, 0.0, 0.0], &["police"])];
        let v = view(&cop, [0.0; 3]);
        let mut out = Out::default();
        let r = call(&mut g, "law_commit", &json!({"crime": "murder"}), &v, &mut out).unwrap();
        assert_eq!(r["wanted"], 2);
        assert!(g.reputation.faction_standing("police") < 0.0, "police standing dropped");
        assert!(call(&mut g, "wanted_bribe", &json!({}), &v, &mut out).unwrap_err().contains("not enough money"));
        assert_eq!(g.law.wanted, 2, "no money, no favour");
        g.economy.money = 2500;
        assert_eq!(call(&mut g, "wanted_bribe", &json!({}), &v, &mut out).unwrap()["cost"], 2000);
        assert_eq!(g.economy.money, 500);
        assert!(call(&mut g, "wanted_set", &json!({"level": 9}), &v, &mut out).is_err());
        assert_eq!(call(&mut g, "wanted_set", &json!({"level": 4}), &v, &mut out).unwrap()["wanted"], 4);
        assert_eq!(call(&mut g, "law_state", &json!({}), &v, &mut out).unwrap()["wanted"], 4);
        assert_eq!(call(&mut g, "law_crimes", &json!({}), &v, &mut out).unwrap()["crimes"].as_object().map(|m| m.len()), Some(13));
        assert!(call(&mut g, "law_nope", &json!({}), &v, &mut out).is_err());
    }
}
