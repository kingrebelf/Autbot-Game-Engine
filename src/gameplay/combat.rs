//! Combat: health, armour, weapons, damage, cover and a small utility AI helper.
//!
//! The player is a [`Fighter`] with health, armour, regeneration (up to a cap, after a delay
//! without damage), resistances per damage type and a downed / dead state. NPCs become fighters
//! when an actor with one of the tracked tags (`fighter`, `enemy`, `police`, `guard` by default)
//! appears in `view.actors`; their health comes from a per-tag table.
//!
//! There is no real ballistics here. A shot resolves with a deterministic hit chance from the
//! distance, the weapon's spread, the shooter's skill and the target's cover, then a roll from the
//! system's own seeded random number generator. Line of sight comes from `WorldView::can_see`.
//!
//! Weapons (the `weapons` key of the gameplay definitions; a list with `id`s or an object keyed by
//! id). Every field but `kind` is optional: missing fields come from the kind's preset.
//!
//! ```json
//! {"weapons": [
//!   {"id": "pistol", "name": "9mm Pistol", "kind": "pistol", "damage": 25, "range": 50, "falloff_start": 20,
//!    "fire_rate": 3, "spread": 3, "clip": 12, "reload": 1.4, "ammo": "ammo_9mm", "noise": 40, "illegal": false},
//!   {"id": "bat", "kind": "melee", "damage": 30},
//!   {"id": "grenade", "kind": "thrown", "blast_radius": 6}
//! ],
//!  "combat": {"health_by_tag": {"police": 120, "boss": 400}, "armor_by_tag": {"police": 50},
//!             "track_tags": ["enemy", "police", "guard", "boss"], "armor_absorb": 0.7,
//!             "hospital": [12, 0, -80], "downed_seconds": 10,
//!             "player": {"max_health": 150, "regen_cap": 60, "resist": {"fall": 0.5}},
//!             "cover": [{"position": [4, 0, 2], "facing": 90, "height": "high"}]}}
//! ```
//!
//! Kinds: melee, pistol, smg, rifle, shotgun, sniper, explosive, thrown. Damage types: bullet,
//! melee, explosion, fire, fall, vehicle. Armour absorbs `armor_absorb` of bullet, melee and
//! explosion damage while it lasts. Explosives and thrown weapons hurt everything within
//! `blast_radius` of the impact (the player too).
//!
//! Reserve ammo is kept per weapon (`owned`); the loaded clip in `clips`. A weapon with an `ammo`
//! item also loads from that inventory item when its reserve runs dry.
//!
//! Events: `weapon_given`, `weapon_equipped`, `weapon_fired`, `noise` {position, loudness},
//! `weapon_reload_started`, `weapon_reloaded`, `weapon_empty`, `actor_damaged`, `actor_killed`
//! {id, tags, weapon, by, type, position, crime}, `player_damaged`, `player_downed`,
//! `player_revived`, `player_died`, `player_respawned`, `player_healed`. Shots, damage and kills by the player carry a
//! `crime` hint (`shots_fired`, `assault`, `murder`, `cop_killing`; configurable) that the glue may
//! pass to the law system.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// What kind of harm a hit does (armour and resistances depend on it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageType {
    Bullet,
    Melee,
    Explosion,
    Fire,
    Fall,
    Vehicle,
}

impl DamageType {
    pub fn parse(s: &str) -> Result<DamageType, String> {
        serde_json::from_value(json!(s)).map_err(|_| format!("unknown damage type '{s}' (use bullet, melee, explosion, fire, fall or vehicle)"))
    }
    pub fn name(self) -> &'static str {
        match self {
            DamageType::Bullet => "bullet",
            DamageType::Melee => "melee",
            DamageType::Explosion => "explosion",
            DamageType::Fire => "fire",
            DamageType::Fall => "fall",
            DamageType::Vehicle => "vehicle",
        }
    }
    /// Armour soaks these.
    pub fn armor_applies(self) -> bool {
        matches!(self, DamageType::Bullet | DamageType::Melee | DamageType::Explosion)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponKind {
    Melee,
    #[default]
    Pistol,
    Smg,
    Rifle,
    Shotgun,
    Sniper,
    Explosive,
    Thrown,
}

const KINDS: &str = "melee, pistol, smg, rifle, shotgun, sniper, explosive, thrown";

impl WeaponKind {
    /// Preset values a weapon of this kind starts from.
    fn preset(self) -> Value {
        // damage, range, falloff_start, fire_rate, spread, clip, reload, pellets, noise, blast
        let (d, r, f, rate, s, c, rl, p, n, b) = match self {
            WeaponKind::Melee => (25.0, 2.0, 2.0, 1.5, 0.0, 0, 0.0, 1, 5.0, 0.0),
            WeaponKind::Pistol => (25.0, 50.0, 20.0, 3.0, 3.0, 12, 1.4, 1, 40.0, 0.0),
            WeaponKind::Smg => (18.0, 40.0, 15.0, 10.0, 6.0, 30, 2.0, 1, 45.0, 0.0),
            WeaponKind::Rifle => (30.0, 120.0, 50.0, 8.0, 3.0, 30, 2.2, 1, 60.0, 0.0),
            WeaponKind::Shotgun => (15.0, 25.0, 8.0, 1.2, 10.0, 8, 3.0, 8, 55.0, 0.0),
            WeaponKind::Sniper => (90.0, 400.0, 200.0, 0.8, 0.5, 5, 3.0, 1, 90.0, 0.0),
            WeaponKind::Explosive => (150.0, 60.0, 60.0, 0.5, 4.0, 1, 4.0, 1, 120.0, 5.0),
            WeaponKind::Thrown => (120.0, 25.0, 25.0, 1.0, 6.0, 1, 1.0, 1, 80.0, 5.0),
        };
        let dtype = match self {
            WeaponKind::Melee => "melee",
            WeaponKind::Explosive | WeaponKind::Thrown => "explosion",
            _ => "bullet",
        };
        let skill = if self == WeaponKind::Melee { "melee" } else { "shooting" };
        json!({"damage": d, "range": r, "falloff_start": f, "fire_rate": rate, "spread": s, "clip": c, "reload": rl,
               "pellets": p, "noise": n, "blast_radius": b, "damage_type": dtype, "skill": skill})
    }
    pub fn is_gun(self) -> bool {
        !matches!(self, WeaponKind::Melee | WeaponKind::Thrown)
    }
}

/// A weapon definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WeaponDef {
    pub id: String,
    pub name: String,
    pub kind: WeaponKind,
    /// Per hit (per pellet for shotguns).
    pub damage: f64,
    pub damage_type: DamageType,
    /// Metres; beyond it a shot cannot hit.
    pub range: f64,
    /// Damage falls off linearly from here to half damage at `range`.
    pub falloff_start: f64,
    /// Shots per second.
    pub fire_rate: f64,
    /// Cone of fire, degrees (full angle).
    pub spread: f64,
    /// Rounds per clip (0 = needs no ammo, like melee).
    pub clip: u32,
    /// Seconds to reload.
    pub reload: f64,
    /// Inventory item used as ammo, if any.
    pub ammo: String,
    pub pellets: u32,
    pub headshot: f64,
    /// How far the shot is heard, metres (the `noise` event's loudness).
    pub noise: f64,
    /// Carrying or using it is a crime (the glue decides what that means).
    pub illegal: bool,
    /// Explosion radius for explosive and thrown weapons.
    pub blast_radius: f64,
    /// Progression skill that improves accuracy with it.
    pub skill: String,
}

impl Default for WeaponDef {
    fn default() -> Self {
        WeaponDef {
            id: String::new(),
            name: String::new(),
            kind: WeaponKind::Pistol,
            damage: 25.0,
            damage_type: DamageType::Bullet,
            range: 50.0,
            falloff_start: 20.0,
            fire_rate: 3.0,
            spread: 3.0,
            clip: 12,
            reload: 1.4,
            ammo: String::new(),
            pellets: 1,
            headshot: 2.0,
            noise: 40.0,
            illegal: false,
            blast_radius: 0.0,
            skill: "shooting".into(),
        }
    }
}

impl WeaponDef {
    /// Parse one weapon: the kind's preset overlaid with the given fields.
    pub fn parse(v: &Value) -> Result<WeaponDef, String> {
        let o = v.as_object().ok_or_else(|| format!("a weapon must be an object, got {v}"))?;
        let id = o.get("id").and_then(|x| x.as_str()).unwrap_or("?").to_string();
        let kind = match o.get("kind") {
            None => WeaponKind::Pistol,
            Some(k) => serde_json::from_value(k.clone()).map_err(|_| format!("weapon '{id}': unknown kind {k} (kinds: {KINDS})"))?,
        };
        let mut base = kind.preset();
        for (k, val) in o {
            base[k.as_str()] = val.clone();
        }
        let mut w: WeaponDef = serde_json::from_value(base).map_err(|e| format!("weapon '{id}': {e}"))?;
        check_id("weapon", &w.id)?;
        if w.name.is_empty() {
            w.name = w.id.replace('_', " ");
        }
        if w.fire_rate <= 0.0 || w.range <= 0.0 || w.damage < 0.0 || w.pellets == 0 {
            return Err(format!("weapon '{}': fire_rate and range must be above 0, damage 0 or more, pellets at least 1", w.id));
        }
        if !w.ammo.is_empty() {
            check_id("item", &w.ammo)?;
        }
        Ok(w)
    }
    fn needs_ammo(&self) -> bool {
        self.clip > 0
    }
}

/// Health and armour of the player or a tracked NPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fighter {
    pub health: f64,
    pub max_health: f64,
    pub armor: f64,
    pub max_armor: f64,
    /// Health per second regained after `regen_delay` seconds without damage, up to `regen_cap`.
    pub regen_rate: f64,
    pub regen_cap: f64,
    pub regen_delay: f64,
    pub since_damage: f64,
    pub downed: bool,
    /// Seconds left before a downed fighter dies.
    pub downed_left: f64,
    pub dead: bool,
    /// Damage multiplier per type (0.5 halves fire damage, 0 makes immune).
    pub resist: BTreeMap<DamageType, f64>,
    /// NPCs: their tags, last position and the gameplay time they were last seen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub pos: [f64; 3],
    pub last_seen: f64,
    /// NPCs: rounds left in their weapon (for `combat_decide`).
    pub ammo: u32,
}

impl Default for Fighter {
    fn default() -> Self {
        Fighter {
            health: 100.0,
            max_health: 100.0,
            armor: 0.0,
            max_armor: 100.0,
            regen_rate: 2.0,
            regen_cap: 50.0,
            regen_delay: 5.0,
            since_damage: 0.0,
            downed: false,
            downed_left: 0.0,
            dead: false,
            resist: BTreeMap::new(),
            tags: vec![],
            pos: [0.0; 3],
            last_seen: 0.0,
            ammo: 30,
        }
    }
}

impl Fighter {
    pub fn alive(&self) -> bool {
        !self.dead
    }
    /// Apply damage; returns (health lost, armour lost).
    pub fn apply(&mut self, amount: f64, ty: DamageType, absorb: f64) -> (f64, f64) {
        if self.dead || amount <= 0.0 || !amount.is_finite() {
            return (0.0, 0.0);
        }
        let mut amount = amount * self.resist.get(&ty).copied().unwrap_or(1.0).max(0.0);
        let mut armor_lost = 0.0;
        if ty.armor_applies() && self.armor > 0.0 {
            armor_lost = (amount * absorb.clamp(0.0, 1.0)).min(self.armor);
            self.armor -= armor_lost;
            amount -= armor_lost;
        }
        let lost = amount.min(self.health.max(0.0));
        self.health = (self.health - amount).max(0.0);
        self.since_damage = 0.0;
        (lost, armor_lost)
    }
    fn hp_frac(&self) -> f64 {
        if self.max_health > 0.0 { (self.health / self.max_health).clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// Cover height: low cover hides a crouching fighter, high cover a standing one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverHeight {
    #[default]
    Low,
    High,
}

/// A cover point given explicitly in `combat.cover`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CoverDef {
    pub position: [f64; 3],
    /// Yaw (degrees) the cover protects against: a threat in that direction is blocked best.
    /// Leave it out for cover that works from every side (a pillar).
    pub facing: Option<f64>,
    pub height: CoverHeight,
}

/// Player settings in `combat.player` (all optional).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerConfig {
    pub max_health: Option<f64>,
    pub max_armor: Option<f64>,
    pub armor: Option<f64>,
    pub regen_rate: Option<f64>,
    pub regen_cap: Option<f64>,
    pub regen_delay: Option<f64>,
    pub resist: Option<BTreeMap<DamageType, f64>>,
}

/// Tunables (the `combat` key).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CombatConfig {
    /// Actors with one of these tags become fighters.
    pub track_tags: Vec<String>,
    pub health_by_tag: BTreeMap<String, f64>,
    pub armor_by_tag: BTreeMap<String, f64>,
    pub default_health: f64,
    /// Share of bullet, melee and explosion damage armour soaks.
    pub armor_absorb: f64,
    /// `entity_hit` engine events hurt tracked actors: `impulse * damage_per_impulse`, or
    /// `hit_damage` when the event has no impulse. Set `engine_hits` false to ignore them.
    pub engine_hits: bool,
    pub damage_per_impulse: f64,
    pub hit_damage: f64,
    pub hit_type: DamageType,
    /// Seconds the player stays downed (and can be revived by healing) before dying; 0 = dies at once.
    pub downed_seconds: f64,
    /// Where the player wakes up after `combat_respawn` (a teleport), if set.
    pub hospital: Option<[f64; 3]>,
    /// Forget tracked actors not seen for this many seconds.
    pub forget_seconds: f64,
    /// Hit chance at point blank for a skill-0 shooter.
    pub base_accuracy: f64,
    /// Hit chance for NPCs shooting at the player (`combat_npc_attack`).
    pub npc_accuracy: f64,
    /// Radius (m) of a body for the spread test.
    pub target_radius: f64,
    /// Hit chance multipliers for a target behind low or high cover.
    pub cover_low: f64,
    pub cover_high: f64,
    /// A cover point protects a fighter within this many metres of it.
    pub cover_radius: f64,
    pub headshot_chance: f64,
    pub cover: Vec<CoverDef>,
    pub player: PlayerConfig,
    /// Crime hints in events the player causes.
    pub crime_shots: String,
    pub crime_assault: String,
    pub crime_kill: String,
    pub crime_kill_police: String,
    /// Tag that makes a kill a `crime_kill_police`.
    pub police_tag: String,
}

impl Default for CombatConfig {
    fn default() -> Self {
        let tags = ["fighter", "enemy", "police", "guard"];
        CombatConfig {
            track_tags: tags.iter().map(|s| s.to_string()).collect(),
            health_by_tag: BTreeMap::from([("fighter".into(), 100.0), ("enemy".into(), 100.0), ("police".into(), 120.0), ("guard".into(), 100.0)]),
            armor_by_tag: BTreeMap::from([("police".into(), 50.0)]),
            default_health: 100.0,
            armor_absorb: 0.7,
            engine_hits: true,
            damage_per_impulse: 2.0,
            hit_damage: 10.0,
            hit_type: DamageType::Melee,
            downed_seconds: 0.0,
            hospital: None,
            forget_seconds: 30.0,
            base_accuracy: 0.95,
            npc_accuracy: 0.6,
            target_radius: 0.45,
            cover_low: 0.6,
            cover_high: 0.3,
            cover_radius: 1.5,
            headshot_chance: 0.1,
            cover: vec![],
            player: PlayerConfig::default(),
            crime_shots: "shots_fired".into(),
            crime_assault: "assault".into(),
            crime_kill: "murder".into(),
            crime_kill_police: "cop_killing".into(),
            police_tag: "police".into(),
        }
    }
}

/// Everything about fighting.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Combat {
    pub weapons: BTreeMap<String, WeaponDef>,
    pub player: Fighter,
    /// Weapons the player owns, with reserve ammo.
    pub owned: BTreeMap<String, u32>,
    /// Rounds loaded per owned weapon.
    pub clips: BTreeMap<String, u32>,
    pub equipped: Option<String>,
    /// Seconds until the equipped weapon may fire again, and until a reload finishes.
    pub cooldown: f64,
    pub reload_left: f64,
    /// Tracked NPC fighters by entity id.
    pub actors: BTreeMap<u32, Fighter>,
    pub config: CombatConfig,
    pub rng: u64,
    pub shots: u64,
    pub hits: u64,
    pub kills: u64,
}

/// Collect `(id, object)` from a list of objects with `id` or an object keyed by id.
fn entries(v: &Value, what: &str) -> Result<Vec<Value>, String> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::Object(m) => Ok(m
            .iter()
            .map(|(k, x)| {
                let mut x = x.clone();
                if let Some(o) = x.as_object_mut() {
                    o.entry("id").or_insert_with(|| json!(k));
                }
                x
            })
            .collect()),
        _ => Err(format!("{what} must be a list of objects with an 'id' or an object keyed by id")),
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn norm(a: [f64; 3]) -> [f64; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if l < 1e-9 { [0.0, 0.0, -1.0] } else { [a[0] / l, a[1] / l, a[2] / l] }
}

fn dot2(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[2] * b[2]
}

fn yaw_dir(yaw: f64) -> [f64; 3] {
    let r = yaw.to_radians();
    [r.sin(), 0.0, -r.cos()]
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A cover point found in the world or the definitions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverPoint {
    pub position: [f64; 3],
    pub facing: Option<f64>,
    pub height: CoverHeight,
}

/// What `combat_decide` weighs for one fighter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DecideInput {
    /// 0..1
    pub health: f64,
    /// 0..1 of a clip
    pub ammo: f64,
    pub distance: f64,
    pub weapon_range: f64,
    pub in_cover: bool,
    pub cover_available: bool,
    pub allies: u32,
    pub can_see: bool,
}

/// Utility scores for attack, take_cover, reload, flee, advance and call_backup; returns the best
/// choice and every score.
pub fn decide(i: &DecideInput) -> (String, BTreeMap<String, f64>) {
    let h = i.health.clamp(0.0, 1.0);
    let ammo = i.ammo.clamp(0.0, 1.0);
    let in_range = i.distance <= i.weapon_range.max(1.0);
    let see = if i.can_see { 1.0 } else { 0.0 };
    let mut s = BTreeMap::new();
    let attack = if ammo > 0.0 { see * (0.35 + 0.4 * h) * if in_range { 1.0 } else { 0.3 } + if i.in_cover { 0.15 } else { 0.0 } * see } else { 0.0 };
    s.insert("attack".to_string(), attack);
    let cover = if !i.in_cover && i.cover_available { (0.3 + 0.6 * (1.0 - h)) * if i.can_see { 1.0 } else { 0.5 } } else { 0.0 };
    s.insert("take_cover".into(), cover);
    let reload = if ammo <= 0.0 { 0.95 } else if ammo < 0.25 { 0.4 * if i.in_cover || !i.can_see { 1.5 } else { 0.7 } } else { 0.0 };
    s.insert("reload".into(), reload);
    let flee = if h < 0.25 { (0.9 - 0.15 * i.allies as f64).max(0.1) } else { 0.05 * (1.0 - h) };
    s.insert("flee".into(), flee);
    let advance = if !in_range { 0.55 + 0.2 * h } else if !i.can_see { 0.5 } else { 0.1 };
    s.insert("advance".into(), advance);
    let backup = if i.allies == 0 && h < 0.6 { 0.55 } else if i.allies < 2 { 0.2 } else { 0.05 };
    s.insert("call_backup".into(), backup);
    let mut best = ("attack".to_string(), f64::MIN);
    // fixed order so ties are deterministic
    for k in ["attack", "take_cover", "reload", "flee", "advance", "call_backup"] {
        let v = s[k];
        if v > best.1 {
            best = (k.to_string(), v);
        }
    }
    for v in s.values_mut() {
        *v = round2(*v);
    }
    (best.0, s)
}

impl Combat {
    /// Load weapons (replacing those with the same id).
    pub fn define_weapons(&mut self, v: &Value) -> Result<(), String> {
        let mut parsed = vec![];
        for (i, w) in entries(v, "weapons")?.iter().enumerate() {
            if w.get("id").is_none() {
                return Err(format!("weapons[{i}] needs an 'id'"));
            }
            parsed.push(WeaponDef::parse(w)?);
        }
        for w in parsed {
            self.weapons.insert(w.id.clone(), w);
        }
        Ok(())
    }

    /// Apply the `combat` settings.
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let mut cur = serde_json::to_value(&self.config).map_err(|e| e.to_string())?;
        let o = v.as_object().ok_or("combat settings must be an object")?;
        for (k, x) in o {
            cur[k.as_str()] = x.clone();
        }
        let c: CombatConfig = serde_json::from_value(cur).map_err(|e| format!("combat: {e}"))?;
        if !(0.0..=1.0).contains(&c.armor_absorb) {
            return Err(format!("combat: armor_absorb must be between 0 and 1, got {}", c.armor_absorb));
        }
        let p = &c.player;
        let pl = &mut self.player;
        if let Some(m) = p.max_health {
            if m <= 0.0 {
                return Err("combat.player.max_health must be above 0".into());
            }
            pl.health = if pl.health >= pl.max_health && !pl.dead { m } else { pl.health.min(m) };
            pl.max_health = m;
        }
        if let Some(m) = p.max_armor {
            pl.max_armor = m.max(0.0);
            pl.armor = pl.armor.min(pl.max_armor);
        }
        // starting armour: the same definitions loaded again must not refill (or strip) it mid-game
        if let Some(a) = p.armor.filter(|_| p.armor != self.config.player.armor) {
            pl.armor = a.clamp(0.0, pl.max_armor);
        }
        if let Some(x) = p.regen_rate {
            pl.regen_rate = x.max(0.0);
        }
        if let Some(x) = p.regen_cap {
            pl.regen_cap = x.max(0.0);
        }
        if let Some(x) = p.regen_delay {
            pl.regen_delay = x.max(0.0);
        }
        if let Some(r) = &p.resist {
            pl.resist = r.clone();
        }
        self.config = c;
        Ok(())
    }

    fn roll(&mut self) -> f64 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.rng >> 33) as f64 / (1u64 << 31) as f64
    }

    /// Heal (positive) or hurt (negative) the player. Healing a downed player revives them.
    pub fn heal_player(&mut self, a: f64, o: &mut Out) {
        if self.player.dead || !a.is_finite() {
            return;
        }
        if a < 0.0 {
            self.damage_player(-a, DamageType::Fall, "script", o);
            return;
        }
        self.player.health = (self.player.health + a).clamp(0.0, self.player.max_health);
        if self.player.downed && self.player.health > 0.0 {
            self.player.downed = false;
            o.event("player_revived", json!({"health": self.player.health}));
        }
        o.event("player_healed", json!({"amount": a, "health": self.player.health}));
    }

    /// Give a weapon (or more ammo for one the player has). A new weapon arrives loaded and is
    /// equipped if nothing is.
    pub fn give_weapon(&mut self, w: &str, a: u32, o: &mut Out) -> Result<(), String> {
        let def = self.weapons.get(w).ok_or_else(|| format!("no weapon '{w}' (weapons: {})", self.weapon_list()))?;
        let clip = def.clip;
        let new = !self.owned.contains_key(w);
        let reserve = self.owned.entry(w.to_string()).or_insert(0);
        *reserve = reserve.saturating_add(a);
        if new {
            let load = clip.min(*reserve);
            *reserve -= load;
            self.clips.insert(w.to_string(), load);
        }
        o.event("weapon_given", json!({"weapon": w, "ammo": a, "new": new}));
        if self.equipped.is_none() {
            self.equipped = Some(w.to_string());
            o.event("weapon_equipped", json!({"weapon": w}));
        }
        Ok(())
    }

    pub fn has_weapon(&self, w: &str) -> bool {
        self.owned.contains_key(w)
    }

    fn weapon_list(&self) -> String {
        if self.weapons.is_empty() { "none defined".into() } else { self.weapons.keys().cloned().collect::<Vec<_>>().join(", ") }
    }

    pub fn equip(&mut self, w: Option<&str>, o: &mut Out) -> Result<(), String> {
        if let Some(w) = w {
            if !self.has_weapon(w) {
                return Err(format!("the player has no '{w}' (owned: {})", self.owned.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
        }
        if self.equipped.as_deref() != w {
            self.equipped = w.map(String::from);
            self.reload_left = 0.0;
            o.event("weapon_equipped", json!({"weapon": w}));
        }
        Ok(())
    }

    pub fn actor(&self, id: u32) -> Option<&Fighter> {
        self.actors.get(&id)
    }

    fn new_actor(&self, a: &ActorView, time: f64) -> Fighter {
        let mut hp: Option<f64> = None;
        let mut armor: f64 = 0.0;
        for t in &a.tags {
            if let Some(h) = self.config.health_by_tag.get(t) {
                hp = Some(hp.map_or(*h, |x: f64| x.max(*h)));
            }
            if let Some(ar) = self.config.armor_by_tag.get(t) {
                armor = armor.max(*ar);
            }
        }
        let hp = hp.unwrap_or(self.config.default_health).max(1.0);
        Fighter { health: hp, max_health: hp, armor, max_armor: armor, regen_rate: 0.0, tags: a.tags.clone(), pos: a.pos, last_seen: time, ..Fighter::default() }
    }

    fn tracks(&self, a: &ActorView) -> bool {
        self.config.track_tags.iter().any(|t| a.has_tag(t))
    }

    /// Make sure an actor in view is tracked (any actor in view may be hurt, tracked tag or not).
    fn ensure_actor(&mut self, id: u32, view: &WorldView) -> bool {
        if self.actors.contains_key(&id) {
            return true;
        }
        if let Some(a) = view.actors.iter().find(|a| a.id == id) {
            let f = self.new_actor(a, view.time);
            self.actors.insert(id, f);
            return true;
        }
        false
    }

    /// Hurt the player. Returns health lost.
    pub fn damage_player(&mut self, amount: f64, ty: DamageType, by: &str, out: &mut Out) -> f64 {
        if self.player.dead {
            return 0.0;
        }
        let (lost, armor) = self.player.apply(amount, ty, self.config.armor_absorb);
        if lost <= 0.0 && armor <= 0.0 {
            return 0.0;
        }
        out.event("player_damaged", json!({"amount": round2(lost), "armor_lost": round2(armor), "health": round2(self.player.health), "armor": round2(self.player.armor), "type": ty.name(), "by": by}));
        if self.player.health <= 0.0 {
            if self.player.downed || self.config.downed_seconds <= 0.0 {
                self.kill_player(by, out);
            } else {
                self.player.downed = true;
                self.player.downed_left = self.config.downed_seconds;
                out.event("player_downed", json!({"by": by, "seconds": self.config.downed_seconds}));
            }
        }
        lost
    }

    fn kill_player(&mut self, by: &str, out: &mut Out) {
        self.player.downed = false;
        self.player.dead = true;
        self.player.health = 0.0;
        self.reload_left = 0.0;
        out.event("player_died", json!({"by": by}));
    }

    /// Hurt a tracked actor (or any actor in view). Returns a result object.
    pub fn damage_actor(&mut self, id: u32, amount: f64, ty: DamageType, weapon: &str, by: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
        if !self.ensure_actor(id, view) {
            return Err(format!("no actor {id} in view or tracked"));
        }
        let absorb = self.config.armor_absorb;
        let by_player = by == "player";
        let (crime_assault, crime_kill, crime_cop, police) =
            (self.config.crime_assault.clone(), self.config.crime_kill.clone(), self.config.crime_kill_police.clone(), self.config.police_tag.clone());
        let Some(f) = self.actors.get_mut(&id) else { return Err(format!("no actor {id}")) };
        if f.dead {
            return Ok(json!({"id": id, "already_dead": true, "damage": 0}));
        }
        let (lost, armor) = f.apply(amount, ty, absorb);
        let mut d = json!({"id": id, "tags": f.tags, "amount": round2(lost), "armor_lost": round2(armor), "health": round2(f.health), "type": ty.name(), "weapon": weapon, "by": by, "position": f.pos});
        let killed = f.health <= 0.0;
        // a killing blow is the kill's crime alone, not an assault as well
        if by_player && !killed {
            d["crime"] = json!(crime_assault);
        }
        out.event("actor_damaged", d);
        if killed {
            f.dead = true;
            let mut k = json!({"id": id, "tags": f.tags, "weapon": weapon, "by": by, "type": ty.name(), "position": f.pos});
            if by_player {
                k["crime"] = json!(if f.tags.iter().any(|t| *t == police) { crime_cop } else { crime_kill });
            }
            out.event("actor_killed", k);
            if by_player {
                self.kills += 1;
            }
        }
        Ok(json!({"id": id, "damage": round2(lost), "armor_lost": round2(armor), "killed": killed}))
    }

    /// Every cover point: explicit ones plus actors tagged `cover` (`high_cover` or `cover_high` for high).
    pub fn cover_points(&self, view: &WorldView) -> Vec<CoverPoint> {
        let mut v: Vec<CoverPoint> = self.config.cover.iter().map(|c| CoverPoint { position: c.position, facing: c.facing, height: c.height }).collect();
        for a in view.actors {
            if a.has_tag("cover") || a.has_tag("high_cover") || a.has_tag("cover_high") {
                let high = a.has_tag("high_cover") || a.has_tag("cover_high");
                v.push(CoverPoint { position: a.pos, facing: if a.has_tag("cover_any") { None } else { Some(a.yaw) }, height: if high { CoverHeight::High } else { CoverHeight::Low } });
            }
        }
        v
    }

    /// The cover protecting a fighter at `pos` from a threat at `threat`: a cover point within
    /// `cover_radius` that lies between them. Returns the best height.
    pub fn cover_at(&self, pos: [f64; 3], threat: [f64; 3], covers: &[CoverPoint]) -> Option<CoverHeight> {
        let to_threat = sub(threat, pos);
        let dt = dist2d(pos, threat);
        let mut best: Option<CoverHeight> = None;
        for c in covers {
            let to_c = sub(c.position, pos);
            if dist2d(pos, c.position) <= self.config.cover_radius && dot2(to_c, to_threat) > 0.0 && dist2d(c.position, threat) < dt {
                if best != Some(CoverHeight::High) {
                    best = Some(c.height);
                }
            }
        }
        best
    }

    /// Score a cover point for a fighter near `pos` hiding from `threat` (0 = useless).
    pub fn cover_score(&self, c: &CoverPoint, pos: [f64; 3], threat: [f64; 3], radius: f64) -> f64 {
        let d = dist2d(pos, c.position);
        let dthreat = dist2d(c.position, threat);
        if d > radius || dthreat < 3.0 {
            return 0.0;
        }
        let height = if c.height == CoverHeight::High { 1.0 } else { 0.7 };
        let facing = match c.facing {
            None => 1.0,
            Some(y) => {
                let f = yaw_dir(y);
                let t = norm(sub(threat, c.position));
                (0.5 + 0.5 * dot2(f, t)).max(0.0)
            }
        };
        // standing behind it must put the cover between fighter and threat: prefer points not
        // further toward the threat than the fighter already is by a lot
        let closer = (dist2d(pos, threat) - dthreat).max(-radius);
        let approach = if closer > 0.0 { 1.0 } else { 0.8 };
        round2(height * facing * approach * (1.0 - 0.5 * d / radius.max(0.1)))
    }

    /// The best cover near `pos` against `threat`, as {position, stand, score, height, distance}.
    pub fn find_cover(&self, pos: [f64; 3], threat: [f64; 3], radius: f64, view: &WorldView) -> Option<Value> {
        let covers = self.cover_points(view);
        let mut best: Option<(f64, CoverPoint)> = None;
        for c in &covers {
            let s = self.cover_score(c, pos, threat, radius);
            if s > 0.0 && best.as_ref().is_none_or(|(b, _)| s > *b) {
                best = Some((s, *c));
            }
        }
        best.map(|(s, c)| {
            // where to stand: just behind the cover, away from the threat
            let away = norm(sub(c.position, threat));
            let stand = [c.position[0] + away[0] * 0.8, c.position[1], c.position[2] + away[2] * 0.8];
            json!({"position": c.position, "stand": stand, "score": s, "height": c.height, "distance": round2(dist2d(pos, c.position))})
        })
    }

    /// The hit chance of a shot from `from` at a body at `to`, or (0, reason).
    pub fn hit_chance(&self, w: &WeaponDef, from: [f64; 3], to: [f64; 3], accuracy: f64, skill: f64, cover: Option<CoverHeight>, view: &WorldView) -> (f64, &'static str) {
        let d = dist(from, to);
        if d > w.range {
            return (0.0, "out_of_range");
        }
        if w.kind != WeaponKind::Melee && !view.can_see(from, [to[0], to[1] + 1.0, to[2]]) {
            return (0.0, "no_line_of_sight");
        }
        let bonus = (skill * 0.025).clamp(0.0, 0.25);
        let mut c = accuracy + bonus;
        if w.kind != WeaponKind::Melee {
            let spread = w.spread.max(0.0) * (1.0 - (skill * 0.05).clamp(0.0, 0.5));
            let r = d * (spread.to_radians() / 2.0).tan();
            let tr = self.config.target_radius.max(0.05);
            if r > tr {
                c *= (tr / r).powi(2);
            }
        }
        c *= match cover {
            Some(CoverHeight::High) => self.config.cover_high,
            Some(CoverHeight::Low) => self.config.cover_low,
            None => 1.0,
        };
        (c.clamp(0.0, 1.0), if cover.is_some() { "in_cover" } else { "clear" })
    }

    fn falloff(w: &WeaponDef, d: f64) -> f64 {
        if d <= w.falloff_start || w.range <= w.falloff_start {
            1.0
        } else {
            1.0 - 0.5 * ((d - w.falloff_start) / (w.range - w.falloff_start)).clamp(0.0, 1.0)
        }
    }

    /// Start reloading the equipped weapon from its reserve. Returns false when there is nothing to load.
    fn start_reload(&mut self, extra: u32, out: &mut Out) -> bool {
        let Some(w) = self.equipped.clone() else { return false };
        let Some(def) = self.weapons.get(&w) else { return false };
        let (clip, secs) = (def.clip, def.reload);
        if !def.needs_ammo() || self.reload_left > 0.0 {
            return false;
        }
        let reserve = self.owned.entry(w.clone()).or_insert(0);
        *reserve = reserve.saturating_add(extra);
        let loaded = self.clips.get(&w).copied().unwrap_or(0);
        if loaded >= clip || *reserve == 0 {
            return false;
        }
        self.reload_left = secs.max(0.01);
        out.event("weapon_reload_started", json!({"weapon": w, "seconds": secs}));
        true
    }

    fn finish_reload(&mut self, out: &mut Out) {
        let Some(w) = self.equipped.clone() else { return };
        let Some(clip) = self.weapons.get(&w).map(|d| d.clip) else { return };
        let loaded = self.clips.get(&w).copied().unwrap_or(0);
        let reserve = self.owned.entry(w.clone()).or_insert(0);
        let n = clip.saturating_sub(loaded).min(*reserve);
        *reserve -= n;
        let r = *reserve;
        self.clips.insert(w.clone(), loaded + n);
        out.event("weapon_reloaded", json!({"weapon": w, "clip": loaded + n, "reserve": r}));
    }

    /// Timers, regeneration, downed countdown, tracking actors in view and engine hits.
    pub fn tick(&mut self, dt: f64, v: &WorldView, o: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.cooldown = (self.cooldown - dt).max(0.0);
        if self.reload_left > 0.0 {
            self.reload_left -= dt;
            if self.reload_left <= 0.0 {
                self.reload_left = 0.0;
                self.finish_reload(o);
            }
        }
        let p = &mut self.player;
        if !p.dead {
            p.since_damage += dt;
            if p.downed {
                p.downed_left -= dt;
                if p.downed_left <= 0.0 {
                    self.kill_player("bleed_out", o);
                }
            } else if p.since_damage >= p.regen_delay {
                let cap = p.regen_cap.min(p.max_health);
                if p.health < cap {
                    p.health = (p.health + p.regen_rate * dt).min(cap);
                }
            }
        }
        // track actors
        for a in v.actors {
            if let Some(f) = self.actors.get_mut(&a.id) {
                f.pos = a.pos;
                f.last_seen = v.time;
                if f.tags != a.tags {
                    f.tags = a.tags.clone();
                }
            } else if self.tracks(a) {
                let f = self.new_actor(a, v.time);
                self.actors.insert(a.id, f);
            }
        }
        let forget = self.config.forget_seconds;
        if !self.actors.is_empty() {
            self.actors.retain(|_, f| v.time - f.last_seen <= forget);
        }
        // engine hits
        if self.config.engine_hits {
            for e in v.engine_events {
                if e.kind != "entity_hit" {
                    continue;
                }
                let Some(id) = e.data.get("id").and_then(|x| x.as_u64()).map(|x| x as u32) else { continue };
                if !self.actors.contains_key(&id) {
                    continue;
                }
                let amount = match e.data.get("impulse").and_then(|x| x.as_f64()) {
                    Some(i) => i.abs() * self.config.damage_per_impulse,
                    None => self.config.hit_damage,
                };
                let ty = e.data.get("type").and_then(|x| x.as_str()).and_then(|s| DamageType::parse(s).ok()).unwrap_or(self.config.hit_type);
                let by = match e.data.get("by") {
                    Some(Value::String(s)) => s.clone(),
                    Some(x) if !x.is_null() => x.to_string(),
                    _ => "world".into(),
                };
                let _ = self.damage_actor(id, amount, ty, "", &by, v, o);
            }
        }
    }

    pub fn summary(&self) -> Value {
        let w = self.equipped.as_deref();
        json!({
            "health": round2(self.player.health), "max_health": self.player.max_health,
            "armor": round2(self.player.armor), "max_armor": self.player.max_armor,
            "downed": self.player.downed, "dead": self.player.dead,
            "equipped": w,
            "clip": w.and_then(|w| self.clips.get(w)).copied().unwrap_or(0),
            "reserve": w.and_then(|w| self.owned.get(w)).copied().unwrap_or(0),
            "reloading": self.reload_left > 0.0,
            "weapons": self.owned.iter().map(|(k, r)| json!({"id": k, "name": self.weapons.get(k).map(|d| d.name.clone()).unwrap_or_default(), "clip": self.clips.get(k).copied().unwrap_or(0), "reserve": r})).collect::<Vec<_>>(),
            "tracked": self.actors.values().filter(|f| !f.dead).count(),
            "kills": self.kills,
        })
    }
}

/// Fire the player's equipped weapon at an actor id, a point or along a direction.
pub fn fire(g: &mut Gameplay, target: Option<u32>, aim_at: Option<[f64; 3]>, direction: Option<[f64; 3]>, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    if g.combat.player.dead || g.combat.player.downed {
        return Err("the player cannot fire while downed or dead".into());
    }
    let wid = g.combat.equipped.clone().ok_or("no weapon equipped (give one with combat_give_weapon, then combat_equip)")?;
    let def = g.combat.weapons.get(&wid).cloned().ok_or_else(|| format!("equipped weapon '{wid}' is not defined"))?;
    if g.combat.reload_left > 0.0 {
        return Ok(json!({"fired": false, "reason": "reloading", "seconds": round2(g.combat.reload_left)}));
    }
    if g.combat.cooldown > 0.0 {
        return Ok(json!({"fired": false, "reason": "cooldown", "seconds": round2(g.combat.cooldown)}));
    }
    if def.needs_ammo() {
        let loaded = g.combat.clips.get(&wid).copied().unwrap_or(0);
        if loaded == 0 {
            let extra = pull_ammo_items(g, &def, out);
            return Ok(if g.combat.start_reload(extra, out) {
                json!({"fired": false, "reason": "reloading", "seconds": def.reload})
            } else {
                out.event("weapon_empty", json!({"weapon": wid}));
                json!({"fired": false, "reason": "out_of_ammo"})
            });
        }
        g.combat.clips.insert(wid.clone(), loaded - 1);
    }
    let c = &mut g.combat;
    c.cooldown = 1.0 / def.fire_rate;
    c.shots += 1;
    let origin = [view.player_pos[0], view.player_pos[1] + 1.5, view.player_pos[2]];
    // resolve what is aimed at
    let mut tpos: Option<[f64; 3]> = None;
    let mut tid = target;
    if let Some(id) = target {
        let a = view.actors.iter().find(|a| a.id == id).ok_or_else(|| format!("no actor {id} in view"))?;
        tpos = Some(a.pos);
    } else if let Some(p) = aim_at {
        tpos = Some(p);
        // an actor standing at the aim point is the target
        tid = view.actors.iter().filter(|a| dist(a.pos, p) <= 1.0 && c.actors.get(&a.id).is_none_or(|f| !f.dead)).map(|a| a.id).next();
    } else {
        let dir = norm(direction.unwrap_or_else(|| yaw_dir(view.player_yaw)));
        let cone = (def.spread.max(2.0) + 4.0).to_radians().cos();
        let mut best: Option<(f64, u32, [f64; 3])> = None;
        for a in view.actors {
            if c.actors.get(&a.id).is_some_and(|f| f.dead) {
                continue;
            }
            let body = [a.pos[0], a.pos[1] + 1.0, a.pos[2]];
            let to = sub(body, origin);
            let d = dist(body, origin);
            if d > def.range || d < 0.01 {
                continue;
            }
            let n = norm(to);
            let cosang = n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2];
            if cosang >= cone && best.as_ref().is_none_or(|(b, _, _)| cosang > *b) {
                best = Some((cosang, a.id, a.pos));
            }
        }
        if let Some((_, id, p)) = best {
            tid = Some(id);
            tpos = Some(p);
        }
    }
    let clip_left = c.clips.get(&wid).copied().unwrap_or(0);
    let mut fired = json!({"weapon": wid, "kind": def.kind, "position": view.player_pos, "target": tid, "illegal": def.illegal, "by": "player", "clip": clip_left});
    if def.kind != WeaponKind::Melee {
        fired["crime"] = json!(c.config.crime_shots);
    }
    out.event("weapon_fired", fired);
    if def.noise > 0.0 {
        out.event("noise", json!({"position": view.player_pos, "loudness": def.noise, "source": "player", "weapon": wid}));
    }
    let Some(tp) = tpos else {
        return Ok(json!({"fired": true, "hit": false, "reason": "no_target", "clip": clip_left}));
    };
    let skill = g.progression.skill(&def.skill);
    let c = &mut g.combat;
    let cover = tid.and_then(|_| {
        let covers = c.cover_points(view);
        c.cover_at(tp, view.player_pos, &covers)
    });
    let (chance, reason) = c.hit_chance(&def, origin, tp, c.config.base_accuracy, skill, cover, view);
    let d = dist(origin, tp);
    let explosive = def.blast_radius > 0.0;
    let mut hits = 0;
    for _ in 0..def.pellets {
        if c.roll() < chance {
            hits += 1;
        }
    }
    let headshot = hits > 0 && !explosive && def.kind != WeaponKind::Melee && c.roll() < c.config.headshot_chance * (1.0 + skill * 0.05);
    let mut result = json!({"fired": true, "hit": hits > 0, "chance": round2(chance), "reason": reason, "target": tid, "distance": round2(d), "clip": clip_left});
    if explosive {
        if chance <= 0.0 && reason != "in_cover" {
            return Ok(result);
        }
        // a miss lands short, toward the shooter
        let center = if hits > 0 {
            tp
        } else {
            let back = norm(sub(view.player_pos, tp));
            [tp[0] + back[0] * 3.0, tp[1], tp[2] + back[2] * 3.0]
        };
        let r = def.blast_radius;
        out.event("explosion", json!({"position": center, "radius": r, "weapon": wid, "by": "player"}));
        let ids: Vec<(u32, f64)> = view.actors.iter().map(|a| (a.id, dist(a.pos, center))).filter(|(_, d)| *d <= r).collect();
        let mut victims = vec![];
        for (id, dd) in ids {
            let dmg = def.damage * (1.0 - dd / r).max(0.0) * if cover_for(c, id, view, center) { 0.5 } else { 1.0 };
            if let Ok(rv) = c.damage_actor(id, dmg, def.damage_type, &wid, "player", view, out) {
                victims.push(rv);
            }
        }
        let pd = dist(view.player_pos, center);
        if pd <= r {
            c.damage_player(def.damage * (1.0 - pd / r), def.damage_type, "player", out);
        }
        if !victims.is_empty() {
            c.hits += 1;
        }
        result["victims"] = json!(victims);
        return Ok(result);
    }
    let Some(id) = tid else { return Ok(result) };
    if hits == 0 {
        return Ok(result);
    }
    c.hits += 1;
    let mut dmg = def.damage * hits as f64 * Combat::falloff(&def, d);
    if headshot {
        dmg *= def.headshot.max(1.0);
    }
    let r = c.damage_actor(id, dmg, def.damage_type, &wid, "player", view, out)?;
    result["damage"] = r["damage"].clone();
    result["killed"] = r["killed"].clone();
    result["headshot"] = json!(headshot);
    result["pellets_hit"] = json!(hits);
    Ok(result)
}

fn cover_for(c: &Combat, id: u32, view: &WorldView, from: [f64; 3]) -> bool {
    let Some(a) = view.actors.iter().find(|a| a.id == id) else { return false };
    let covers = c.cover_points(view);
    c.cover_at(a.pos, from, &covers) == Some(CoverHeight::High)
}

/// Move ammo items from the inventory into the equipped weapon's reserve if it is short.
fn pull_ammo_items(g: &mut Gameplay, def: &WeaponDef, out: &mut Out) -> u32 {
    if def.ammo.is_empty() {
        return 0;
    }
    let reserve = g.combat.owned.get(&def.id).copied().unwrap_or(0);
    let loaded = g.combat.clips.get(&def.id).copied().unwrap_or(0);
    let need = def.clip.saturating_sub(loaded).saturating_sub(reserve);
    let n = need.min(g.inventory.count(&def.ammo));
    if n > 0 && g.inventory.remove(&def.ammo, n, out).is_ok() { n } else { 0 }
}

/// An NPC shoots at the player with a weapon definition (hit chance uses the player's cover).
pub fn npc_attack(g: &mut Gameplay, actor: u32, weapon: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let c = &mut g.combat;
    let def = c.weapons.get(weapon).cloned().ok_or_else(|| format!("no weapon '{weapon}' (weapons: {})", c.weapon_list()))?;
    let a = view.actors.iter().find(|a| a.id == actor).ok_or_else(|| format!("no actor {actor} in view"))?;
    c.ensure_actor(actor, view);
    if c.actors.get(&actor).is_some_and(|f| f.dead) {
        return Err(format!("actor {actor} is dead"));
    }
    if c.player.dead {
        return Ok(json!({"hit": false, "reason": "player_dead"}));
    }
    if let Some(f) = c.actors.get_mut(&actor) {
        if def.needs_ammo() {
            if f.ammo == 0 {
                return Ok(json!({"hit": false, "reason": "out_of_ammo"}));
            }
            f.ammo -= 1;
        }
    }
    let from = [a.pos[0], a.pos[1] + 1.5, a.pos[2]];
    let covers = c.cover_points(view);
    let cover = c.cover_at(view.player_pos, a.pos, &covers);
    let mut acc = c.config.npc_accuracy;
    if view.player_crouched {
        acc *= 0.8;
    }
    if view.player_running {
        acc *= 0.8;
    }
    if view.player_in_vehicle {
        acc *= 0.7;
    }
    let (chance, reason) = c.hit_chance(&def, from, view.player_pos, acc, 0.0, cover, view);
    out.event("weapon_fired", json!({"weapon": weapon, "kind": def.kind, "position": a.pos, "by": actor, "target": "player"}));
    if def.noise > 0.0 {
        out.event("noise", json!({"position": a.pos, "loudness": def.noise, "source": actor, "weapon": weapon}));
    }
    let mut hits = 0;
    for _ in 0..def.pellets {
        if c.roll() < chance {
            hits += 1;
        }
    }
    let mut dmg = 0.0;
    if hits > 0 {
        let d = dist(from, view.player_pos);
        dmg = c.damage_player(def.damage * hits as f64 * Combat::falloff(&def, d), def.damage_type, &actor.to_string(), out);
    }
    Ok(json!({"hit": hits > 0, "chance": round2(chance), "reason": reason, "damage": round2(dmg), "health": round2(c.player.health)}))
}

/// Bring the player back after death (full health, at the hospital if one is set).
pub fn respawn(c: &mut Combat, out: &mut Out) -> Value {
    c.player.dead = false;
    c.player.downed = false;
    c.player.health = c.player.max_health;
    c.player.since_damage = 0.0;
    c.cooldown = 0.0;
    c.reload_left = 0.0;
    c.player.downed_left = 0.0;
    out.event("player_respawned", json!({"position": c.config.hospital, "health": c.player.health}));
    if let Some(p) = c.config.hospital {
        out.effect(Effect::Teleport { position: p });
    }
    json!({"health": c.player.health, "position": c.config.hospital})
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "combat_state", doc: "The player's health, armour, weapons and ammo, and the tracked NPC fighters.", params: &[], returns: "{player, equipped, weapons: [{id, clip, reserve}], actors: [{id, health, armor, dead, tags}], kills}" },
        OpSpec {
            name: "combat_fire",
            doc: "Fire the player's equipped weapon at an actor id, at a point, or along a direction (default: where the player faces). Respects fire rate, ammo and reloading, and raises weapon_fired, noise, actor_damaged and actor_killed.",
            params: const { &[p("target", "int", false, "Entity id of the actor to shoot."), p("position", "vec3", false, "Point to aim at (explosives blow up there)."), p("direction", "vec3", false, "Direction to fire in; the closest actor in the cone is hit.")] },
            returns: "{fired, hit, chance, reason, target, damage?, killed?, headshot?}",
        },
        OpSpec { name: "combat_reload", doc: "Reload the equipped weapon from its reserve (and its ammo item in the inventory).", params: &[], returns: "{reloading, seconds}" },
        OpSpec { name: "combat_equip", doc: "Equip an owned weapon, or holster with no weapon.", params: const { &[p("weapon", "str", false, "Weapon id; leave out to holster.")] }, returns: "{equipped}" },
        OpSpec { name: "combat_give_weapon", doc: "Give the player a weapon and reserve ammo (or more ammo for one they own).", params: const { &[p("weapon", "str", true, "Weapon id."), p("ammo", "int", false, "Reserve rounds (default 0).")] }, returns: "{weapon, clip, reserve}" },
        OpSpec {
            name: "combat_damage",
            doc: "Apply damage to the player or an actor (scripts, traps, engine events). Armour and resistances apply.",
            params: const { &[p("target", "any", true, "\"player\" or an actor entity id."), p("amount", "num", true, "Damage points."), p("type", "str", false, "bullet, melee, explosion, fire, fall or vehicle (default bullet)."), p("by", "str", false, "Who did it (\"player\" makes it a crime hint).")] },
            returns: "{damage, killed}",
        },
        OpSpec { name: "combat_heal", doc: "Heal the player (revives a downed player), and optionally give armour.", params: const { &[p("amount", "num", true, "Health points."), p("armor", "num", false, "Armour points to add.")] }, returns: "{health, armor}" },
        OpSpec {
            name: "combat_cover",
            doc: "Find the best cover near a position against a threat position. Cover is good when it lies between the fighter and the threat.",
            params: const { &[p("position", "vec3", true, "Where the fighter is."), p("threat", "vec3", true, "Where the danger is."), p("radius", "num", false, "Search radius in metres (default 15).")] },
            returns: "{position, stand, score, height, distance} or null",
        },
        OpSpec {
            name: "combat_decide",
            doc: "Utility AI for an NPC: scores attack, take_cover, reload, flee, advance and call_backup from its health, ammo, distance to the player, cover and allies, and returns the best. Pass an actor id, or the inputs directly.",
            params: const { &[
                p("actor", "int", false, "Tracked actor id (inputs are read from the world)."),
                p("weapon", "str", false, "Weapon the actor uses (range, clip)."),
                p("inputs", "obj", false, "{health 0..1, ammo 0..1, distance, weapon_range, in_cover, cover_available, allies, can_see}"),
            ] },
            returns: "{choice, scores, inputs}",
        },
        OpSpec { name: "combat_npc_attack", doc: "Resolve one shot from an NPC at the player with a weapon definition, using the player's cover, stance and distance.", params: const { &[p("actor", "int", true, "Shooter's entity id."), p("weapon", "str", true, "Weapon id.")] }, returns: "{hit, chance, reason, damage, health}" },
        OpSpec { name: "combat_respawn", doc: "Bring the player back with full health (at the hospital, if configured). Raises player_respawned.", params: &[], returns: "{health, position}" },
    ]
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

fn need_vec3(p: &Value, k: &str) -> Result<[f64; 3], String> {
    vec3(p.get(k)).ok_or_else(|| format!("'{k}' must be [x, y, z]"))
}

fn actor_id(v: &Value, k: &str) -> Result<u32, String> {
    v.as_u64().filter(|x| *x <= u32::MAX as u64).map(|x| x as u32).ok_or_else(|| format!("'{k}' must be an entity id (a whole number)"))
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "combat_state" => {
            let c = &g.combat;
            Ok(json!({
                "player": c.player, "equipped": c.equipped, "reload_left": round2(c.reload_left), "cooldown": round2(c.cooldown),
                "weapons": c.owned.iter().map(|(k, r)| json!({"id": k, "clip": c.clips.get(k).copied().unwrap_or(0), "reserve": r})).collect::<Vec<_>>(),
                "actors": c.actors.iter().map(|(id, f)| json!({"id": id, "health": round2(f.health), "armor": round2(f.armor), "dead": f.dead, "tags": f.tags})).collect::<Vec<_>>(),
                "kills": c.kills, "shots": c.shots, "hits": c.hits,
            }))
        }
        "combat_fire" => {
            let target = match p.get("target") {
                Some(x) if !x.is_null() => Some(actor_id(x, "target")?),
                _ => None,
            };
            let pos = match p.get("position") {
                Some(x) if !x.is_null() => Some(need_vec3(p, "position")?),
                _ => None,
            };
            let dir = match p.get("direction") {
                Some(x) if !x.is_null() => Some(need_vec3(p, "direction")?),
                _ => None,
            };
            fire(g, target, pos, dir, v, o)
        }
        "combat_reload" => {
            let def = g.combat.equipped.as_ref().and_then(|w| g.combat.weapons.get(w)).cloned().ok_or("no weapon equipped")?;
            let extra = pull_ammo_items(g, &def, o);
            let ok = g.combat.start_reload(extra, o);
            Ok(json!({"reloading": ok || g.combat.reload_left > 0.0, "seconds": round2(g.combat.reload_left)}))
        }
        "combat_equip" => {
            let w = p.get("weapon").and_then(|x| x.as_str());
            g.combat.equip(w, o)?;
            Ok(json!({"equipped": g.combat.equipped}))
        }
        "combat_give_weapon" => {
            let w = p.get("weapon").and_then(|x| x.as_str()).ok_or("weapon is required")?;
            let ammo = p.get("ammo").and_then(|x| x.as_u64()).unwrap_or(0).min(u32::MAX as u64) as u32;
            g.combat.give_weapon(w, ammo, o)?;
            Ok(json!({"weapon": w, "clip": g.combat.clips.get(w).copied().unwrap_or(0), "reserve": g.combat.owned.get(w).copied().unwrap_or(0)}))
        }
        "combat_damage" => {
            let amount = p.get("amount").and_then(|x| x.as_f64()).ok_or("amount is required")?;
            if !(0.0..=1e6).contains(&amount) {
                return Err("amount must be between 0 and 1000000".into());
            }
            let ty = match p.get("type").and_then(|x| x.as_str()) {
                Some(s) => DamageType::parse(s)?,
                None => DamageType::Bullet,
            };
            let by = p.get("by").and_then(|x| x.as_str()).unwrap_or("script");
            match p.get("target") {
                Some(Value::String(s)) if s == "player" => {
                    let lost = g.combat.damage_player(amount, ty, by, o);
                    Ok(json!({"damage": round2(lost), "killed": g.combat.player.dead, "downed": g.combat.player.downed, "health": round2(g.combat.player.health)}))
                }
                Some(x) => {
                    let id = actor_id(x, "target").map_err(|_| "target must be \"player\" or an actor entity id".to_string())?;
                    g.combat.damage_actor(id, amount, ty, "", by, v, o)
                }
                None => Err("target is required (\"player\" or an actor entity id)".into()),
            }
        }
        "combat_heal" => {
            let amount = p.get("amount").and_then(|x| x.as_f64()).ok_or("amount is required")?;
            if amount < 0.0 {
                return Err("amount must be 0 or more (use combat_damage to hurt)".into());
            }
            if g.combat.player.dead {
                return Err("the player is dead: use combat_respawn".into());
            }
            g.combat.heal_player(amount, o);
            if let Some(a) = p.get("armor").and_then(|x| x.as_f64()) {
                let pl = &mut g.combat.player;
                pl.armor = (pl.armor + a.max(0.0)).min(pl.max_armor);
            }
            Ok(json!({"health": round2(g.combat.player.health), "armor": round2(g.combat.player.armor)}))
        }
        "combat_cover" => {
            let pos = need_vec3(p, "position")?;
            let threat = need_vec3(p, "threat")?;
            let r = p.get("radius").and_then(|x| x.as_f64()).unwrap_or(15.0).clamp(0.5, 200.0);
            Ok(g.combat.find_cover(pos, threat, r, v).unwrap_or(Value::Null))
        }
        "combat_decide" => {
            let mut input = match p.get("inputs") {
                Some(x) if !x.is_null() => serde_json::from_value::<DecideInput>(x.clone()).map_err(|e| format!("inputs: {e}"))?,
                _ => DecideInput { health: 1.0, ammo: 1.0, distance: 10.0, weapon_range: 50.0, can_see: true, ..Default::default() },
            };
            let wdef = match p.get("weapon").and_then(|x| x.as_str()) {
                Some(w) => Some(g.combat.weapons.get(w).cloned().ok_or_else(|| format!("no weapon '{w}' (weapons: {})", g.combat.weapon_list()))?),
                None => None,
            };
            if let Some(w) = &wdef {
                input.weapon_range = w.range;
            }
            if let Some(x) = p.get("actor").filter(|x| !x.is_null()) {
                let id = actor_id(x, "actor")?;
                let a = v.actors.iter().find(|a| a.id == id).cloned().ok_or_else(|| format!("no actor {id} in view"))?;
                g.combat.ensure_actor(id, v);
                let f = g.combat.actors.get(&id).cloned().unwrap_or_default();
                let covers = g.combat.cover_points(v);
                input.health = f.hp_frac();
                let clip = wdef.as_ref().map(|w| w.clip).unwrap_or(30).max(1);
                input.ammo = (f.ammo as f64 / clip as f64).min(1.0);
                input.distance = dist(a.pos, v.player_pos);
                input.in_cover = g.combat.cover_at(a.pos, v.player_pos, &covers).is_some();
                input.cover_available = covers.iter().any(|c| g.combat.cover_score(c, a.pos, v.player_pos, 15.0) > 0.0);
                let group: Vec<&String> = a.tags.iter().filter(|t| g.combat.config.track_tags.contains(t)).collect();
                input.allies = v
                    .actors
                    .iter()
                    .filter(|b| b.id != id && dist(b.pos, a.pos) <= 30.0 && b.tags.iter().any(|t| group.contains(&t)) && g.combat.actors.get(&b.id).is_none_or(|f| !f.dead))
                    .count() as u32;
                input.can_see = v.can_see([a.pos[0], a.pos[1] + 1.5, a.pos[2]], [v.player_pos[0], v.player_pos[1] + 1.0, v.player_pos[2]]);
            }
            let (choice, scores) = decide(&input);
            Ok(json!({"choice": choice, "scores": scores, "inputs": input}))
        }
        "combat_npc_attack" => {
            let id = actor_id(p.get("actor").ok_or("actor is required")?, "actor")?;
            let w = p.get("weapon").and_then(|x| x.as_str()).ok_or("weapon is required")?;
            npc_attack(g, id, w, v, o)
        }
        "combat_respawn" => {
            let was_dead = g.combat.player.dead;
            let r = respawn(&mut g.combat, o);
            if was_dead {
                // the police stop looking for somebody who died
                g.law.stand_down("died", o);
            }
            Ok(r)
        }
        _ => Err(format!("no combat op '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Gameplay {
        let mut g = Gameplay::default();
        g.define(&json!({
            "weapons": [{"id": "pistol", "kind": "pistol", "clip": 2, "ammo": "ammo_9mm"}, {"id": "bat", "kind": "melee"}, {"id": "grenade", "kind": "thrown"}],
            "combat": {"base_accuracy": 1.0, "hospital": [5, 0, 5]}
        }))
        .unwrap();
        g
    }

    fn actor(id: u32, pos: [f64; 3], tag: &str) -> ActorView {
        ActorView { id, pos, yaw: 0.0, tags: vec![tag.into()], name: String::new() }
    }

    fn view(actors: &[ActorView]) -> WorldView<'_> {
        let mut w = WorldView::empty();
        w.actors = actors;
        w
    }

    #[test]
    fn weapons_parse_with_presets_and_errors() {
        let g = setup();
        let p = &g.combat.weapons["pistol"];
        assert_eq!(p.clip, 2);
        assert_eq!(p.range, 50.0);
        assert_eq!(g.combat.weapons["bat"].damage_type, DamageType::Melee);
        assert_eq!(g.combat.weapons["grenade"].blast_radius, 5.0);
        let mut c = Combat::default();
        let e = c.define_weapons(&json!([{"id": "x", "kind": "laser"}])).unwrap_err();
        assert!(e.contains("unknown kind") && e.contains("shotgun"), "{e}");
        let e = c.define_weapons(&json!({"x": {"dmg": 3}})).unwrap_err();
        assert!(e.contains("weapon 'x'") && e.contains("dmg"), "{e}");
        assert!(c.configure(&json!({"armor_absorb": 2})).is_err());
        assert!(c.configure(&json!({"bogus": 1})).unwrap_err().contains("bogus"));
        let e = c.give_weapon("nope", 1, &mut Out::default()).unwrap_err();
        assert!(e.contains("no weapon 'nope'"));
    }

    #[test]
    fn armor_resist_regen_and_death() {
        let mut c = Combat::default();
        let mut out = Out::default();
        c.player.armor = 50.0;
        c.player.resist.insert(DamageType::Fire, 0.5);
        c.damage_player(40.0, DamageType::Bullet, "x", &mut out);
        assert!((c.player.armor - 22.0).abs() < 1e-9);
        assert!((c.player.health - 88.0).abs() < 1e-9);
        c.damage_player(20.0, DamageType::Fire, "x", &mut out);
        assert!((c.player.health - 78.0).abs() < 1e-9);
        c.player.health = 20.0;
        let v = WorldView::empty();
        c.tick(2.0, &v, &mut out);
        assert_eq!(c.player.health, 20.0);
        for _ in 0..100 {
            c.tick(1.0, &v, &mut out);
        }
        assert_eq!(c.player.health, 50.0); // regen cap
        c.damage_player(500.0, DamageType::Explosion, "x", &mut out);
        assert!(c.player.dead);
        assert!(out.events.iter().any(|e| e.kind == "player_died"));
        let mut out = Out::default();
        respawn(&mut c, &mut out);
        assert!(!c.player.dead && c.player.health == 100.0);
    }

    #[test]
    fn downed_then_revived_or_bleeds_out() {
        let mut c = Combat::default();
        c.configure(&json!({"downed_seconds": 5})).unwrap();
        let mut out = Out::default();
        c.damage_player(200.0, DamageType::Bullet, "cop", &mut out);
        assert!(c.player.downed && !c.player.dead);
        c.heal_player(30.0, &mut out);
        assert!(!c.player.downed && c.player.health == 30.0);
        c.damage_player(200.0, DamageType::Bullet, "cop", &mut out);
        let v = WorldView::empty();
        c.tick(6.0, &v, &mut out);
        assert!(c.player.dead);
    }

    #[test]
    fn firing_kills_tracks_ammo_and_reloads() {
        let mut g = setup();
        let mut out = Out::default();
        g.combat.give_weapon("pistol", 3, &mut out).unwrap();
        assert_eq!(g.combat.clips["pistol"], 2);
        let actors = [actor(7, [0.0, 0.0, -5.0], "enemy")];
        let v = view(&actors);
        g.combat.tick(0.016, &v, &mut out);
        assert_eq!(g.combat.actors[&7].health, 100.0);
        let r = call(&mut g, "combat_fire", &json!({"target": 7}), &v, &mut out).unwrap();
        assert_eq!(r["hit"], json!(true), "{r}");
        assert!(out.events.iter().any(|e| e.kind == "noise" && e.data["loudness"] == json!(40.0)));
        assert!(out.events.iter().any(|e| e.kind == "weapon_fired" && e.data["crime"] == json!("shots_fired")));
        // cooldown
        let r = call(&mut g, "combat_fire", &json!({"target": 7}), &v, &mut out).unwrap();
        assert_eq!(r["reason"], json!("cooldown"));
        g.combat.tick(1.0, &v, &mut out);
        call(&mut g, "combat_fire", &json!({"direction": [0, 0, -1]}), &v, &mut out).unwrap();
        g.combat.tick(1.0, &v, &mut out);
        // clip empty -> reload from reserve (3) plus ammo items
        g.inventory.add("ammo_9mm", 5, &mut out).unwrap();
        let r = call(&mut g, "combat_fire", &json!({"target": 7}), &v, &mut out).unwrap();
        assert_eq!(r["reason"], json!("reloading"));
        g.combat.tick(2.0, &v, &mut out);
        assert_eq!(g.combat.clips["pistol"], 2);
        let mut out = Out::default();
        for _ in 0..4 {
            g.combat.tick(1.0, &v, &mut out);
            let _ = call(&mut g, "combat_fire", &json!({"target": 7}), &v, &mut out);
        }
        let k = out.events.iter().find(|e| e.kind == "actor_killed").expect("killed");
        assert_eq!(k.data["by"], json!("player"));
        assert_eq!(k.data["tags"], json!(["enemy"]));
        assert_eq!(k.data["crime"], json!("murder"));
        assert_eq!(g.combat.kills, 1);
    }

    #[test]
    fn hit_chance_falls_with_distance_cover_and_sight() {
        let g = setup();
        let c = &g.combat;
        let w = &c.weapons["pistol"];
        let v = WorldView::empty();
        let (near, _) = c.hit_chance(w, [0.0; 3], [0.0, 0.0, -5.0], 0.9, 0.0, None, &v);
        let (far, _) = c.hit_chance(w, [0.0; 3], [0.0, 0.0, -40.0], 0.9, 0.0, None, &v);
        let (cov, r) = c.hit_chance(w, [0.0; 3], [0.0, 0.0, -5.0], 0.9, 0.0, Some(CoverHeight::High), &v);
        assert!(near > far && near > cov && r == "in_cover");
        assert_eq!(c.hit_chance(w, [0.0; 3], [0.0, 0.0, -80.0], 0.9, 0.0, None, &v).1, "out_of_range");
        let blind = |_: [f64; 3], _: [f64; 3]| false;
        let mut v2 = WorldView::empty();
        v2.line_of_sight = Some(&blind);
        assert_eq!(c.hit_chance(w, [0.0; 3], [0.0, 0.0, -5.0], 0.9, 0.0, None, &v2).0, 0.0);
    }

    #[test]
    fn cover_search_and_in_cover() {
        let mut c = Combat::default();
        c.configure(&json!({"cover": [{"position": [0, 0, -1], "height": "high"}, {"position": [10, 0, 10], "height": "low"}]})).unwrap();
        let v = WorldView::empty();
        let covers = c.cover_points(&v);
        // threat to the north: the cover at z=-1 is between
        assert_eq!(c.cover_at([0.0; 3], [0.0, 0.0, -20.0], &covers), Some(CoverHeight::High));
        assert_eq!(c.cover_at([0.0; 3], [0.0, 0.0, 20.0], &covers), None);
        let best = c.find_cover([1.0, 0.0, 0.0], [0.0, 0.0, -20.0], 15.0, &v).unwrap();
        assert_eq!(best["position"], json!([0.0, 0.0, -1.0]));
        assert!(best["score"].as_f64().unwrap() > 0.0);
        let actors = [ActorView { id: 1, pos: [2.0, 0.0, 0.0], yaw: 0.0, tags: vec!["cover".into()], name: String::new() }];
        assert_eq!(c.cover_points(&view(&actors)).len(), 3);
    }

    #[test]
    fn decide_prefers_sensible_choices() {
        let base = DecideInput { health: 1.0, ammo: 1.0, distance: 10.0, weapon_range: 50.0, can_see: true, cover_available: true, ..Default::default() };
        assert_eq!(decide(&base).0, "attack");
        assert_eq!(decide(&DecideInput { ammo: 0.0, ..base.clone() }).0, "reload");
        assert_eq!(decide(&DecideInput { health: 0.1, cover_available: false, ..base.clone() }).0, "flee");
        assert_eq!(decide(&DecideInput { health: 0.4, ..base.clone() }).0, "take_cover");
        assert_eq!(decide(&DecideInput { distance: 100.0, ..base.clone() }).0, "advance");
        let mut g = setup();
        let actors = [actor(3, [0.0, 0.0, -10.0], "guard")];
        let r = call(&mut g, "combat_decide", &json!({"actor": 3, "weapon": "pistol"}), &view(&actors), &mut Out::default()).unwrap();
        assert!(r["scores"]["attack"].as_f64().is_some());
    }

    #[test]
    fn engine_hits_explosions_and_damage_op() {
        let mut g = setup();
        let actors = [actor(1, [0.0, 0.0, -10.0], "enemy"), actor(2, [1.0, 0.0, -10.0], "police")];
        let evs = [GameEvent::new("entity_hit", json!({"id": 1, "impulse": 10}))];
        let mut v = view(&actors);
        v.engine_events = &evs;
        let mut out = Out::default();
        g.combat.tick(0.1, &v, &mut out);
        assert_eq!(g.combat.actors[&1].health, 80.0);
        let v = view(&actors);
        g.combat.give_weapon("grenade", 2, &mut out).unwrap();
        g.combat.equip(Some("grenade"), &mut out).unwrap();
        let r = call(&mut g, "combat_fire", &json!({"position": [0.5, 0, -10]}), &v, &mut out).unwrap();
        assert_eq!(r["victims"].as_array().unwrap().len(), 2, "{r}");
        assert!(out.events.iter().any(|e| e.kind == "explosion"));
        let r = call(&mut g, "combat_damage", &json!({"target": 2, "amount": 500, "by": "player"}), &v, &mut out).unwrap();
        assert_eq!(r["killed"], json!(true));
        assert!(out.events.iter().any(|e| e.kind == "actor_killed" && e.data["crime"] == json!("cop_killing")));
        assert!(call(&mut g, "combat_damage", &json!({"target": 99, "amount": 5}), &v, &mut out).is_err());
        assert!(call(&mut g, "combat_damage", &json!({"target": "player", "amount": 5, "type": "acid"}), &v, &mut out).unwrap_err().contains("acid"));
    }

    #[test]
    fn respawn_teleports_and_save_round_trip() {
        let mut g = setup();
        let mut out = Out::default();
        g.combat.give_weapon("bat", 0, &mut out).unwrap();
        g.combat.damage_player(1000.0, DamageType::Fall, "world", &mut out);
        let r = call(&mut g, "combat_respawn", &json!({}), &WorldView::empty(), &mut out).unwrap();
        assert_eq!(r["position"], json!([5.0, 0.0, 5.0]));
        assert!(out.effects.contains(&Effect::Teleport { position: [5.0, 0.0, 5.0] }));
        let s = serde_json::to_value(&g.combat).unwrap();
        let back: Combat = serde_json::from_value(s).unwrap();
        assert!(back.has_weapon("bat"));
        assert_eq!(back.weapons["pistol"], g.combat.weapons["pistol"]);
        assert_eq!(back.config, g.combat.config);
        assert_eq!(ops().len(), 11);
        assert!(call(&mut g, "combat_nope", &json!({}), &WorldView::empty(), &mut out).is_err());
    }
}
