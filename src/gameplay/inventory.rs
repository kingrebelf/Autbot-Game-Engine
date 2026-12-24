//! Inventory: item definitions, what the player carries, named containers (stashes, car trunks,
//! safehouse storage) and equipment slots.
//!
//! Items are defined in the `items` key of the gameplay definitions, as a list of objects with an
//! `id`, or as an object keyed by id:
//!
//! ```json
//! {"items": [
//!   {"id": "medkit", "name": "Med Kit", "category": "consumable", "weight": 0.5, "max_stack": 5,
//!    "value": 60, "consumed_on_use": true, "use_actions": [{"do": "health", "amount": 50}]},
//!   {"id": "lockpick", "name": "Lockpick", "category": "tool", "weight": 0.1, "value": 20, "illegal": true},
//!   {"id": "vest", "name": "Kevlar Vest", "category": "clothing", "weight": 4, "value": 400, "slot": "body"}
//! ]}
//! ```
//!
//! Fields of an item (all optional except `id`): `name`, `description`, `category` (weapon, ammo,
//! consumable, key, document, valuable, tool, clothing, junk or any other word), `weight` (kg),
//! `max_stack` (how many fit in one inventory slot; 0 = no limit), `value` (base price in money),
//! `illegal` (contraband the police confiscate and honest shops refuse), `use_actions` (actions run
//! when the item is used, see [`Action`]), `consumed_on_use`, `slot` (the equipment slot it goes
//! in), `tags` (free words other systems and conditions can look for) and `icon`.
//!
//! Settings (the `inventory_configure` op, or the wrapper form `{"items": {"config": {...}, "list": [...]}}`):
//! `max_weight` in kg (default 30, 0 = unlimited), `max_slots` (inventory slots, default 0 =
//! unlimited; each stack of `max_stack` items takes one) and `slots` (equipment slot names,
//! default hand, body, head, legs, feet, back, accessory).
//!
//! While no items are defined at all, any id can be added (quick prototyping). Once items are
//! defined, an unknown id is an error with a "did you mean" hint.
//!
//! Containers are named stores of items that are not on the player (a stash, a car trunk, a
//! safehouse locker). They hold any number of items unless a weight capacity is set for them.
//!
//! Items handed over by an action (a mission reward, a gift) are never lost: what does not fit
//! waits (`item_waiting`, and `waiting` in `inventory_state`) and is added as soon as there is room.
//!
//! Events: `item_added`, `item_removed`, `item_used`, `inventory_full`, `item_waiting`, `item_dropped`,
//! `item_stored`, `item_retrieved`, `item_equipped`, `item_unequipped`, `items_confiscated`.
//!
//! This module also holds small helpers the other systems of this framework share: [`def_list`]
//! (parse "list of objects with id, or object keyed by id"), [`unknown_id`] (error with a
//! did-you-mean) and the `arg_*` readers for operation parameters.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn default_slots() -> Vec<String> {
    ["hand", "body", "head", "legs", "feet", "back", "accessory"].iter().map(|s| s.to_string()).collect()
}

/// One kind of item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ItemDef {
    pub id: String,
    pub name: String,
    pub description: String,
    /// weapon, ammo, consumable, key, document, valuable, tool, clothing, junk... (free word).
    pub category: String,
    /// Kilograms per item.
    pub weight: f64,
    /// Items per inventory slot (0 = no limit).
    pub max_stack: u32,
    /// Base price; shops buy and sell around it.
    pub value: i64,
    /// Contraband: police confiscate it, only fences buy it.
    pub illegal: bool,
    /// Run when the item is used.
    #[serde(alias = "on_use")]
    pub use_actions: Vec<Action>,
    pub consumed_on_use: bool,
    /// Equipment slot (hand, body, head...), if it can be equipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

impl ItemDef {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }
    pub fn has_tag(&self, t: &str) -> bool {
        self.tags.iter().any(|x| x == t)
    }
}

/// Inventory settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InventoryConfig {
    /// Carry limit in kg (0 = unlimited).
    pub max_weight: f64,
    /// Inventory slots (0 = unlimited). Each stack of up to `max_stack` items takes one.
    pub max_slots: u32,
    /// Equipment slot names.
    pub slots: Vec<String>,
}

impl Default for InventoryConfig {
    fn default() -> Self {
        InventoryConfig { max_weight: 30.0, max_slots: 0, slots: default_slots() }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Inventory {
    pub defs: BTreeMap<String, ItemDef>,
    /// What the player carries: item id -> count.
    pub items: BTreeMap<String, u32>,
    pub config: InventoryConfig,
    /// Equipment slot -> item id (equipped items still count as carried).
    pub equipped: BTreeMap<String, String>,
    /// Named stores: container id -> item id -> count.
    pub containers: BTreeMap<String, BTreeMap<String, u32>>,
    /// Weight limits of containers in kg (missing or 0 = unlimited).
    pub container_capacity: BTreeMap<String, f64>,
    /// Items the game handed over that did not fit: they arrive by themselves as soon as there is
    /// room (so a full bag cannot lose a mission's keycard).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub waiting: BTreeMap<String, u32>,
}

impl Inventory {
    /// Add or replace item definitions (a list of objects with `id`, an object keyed by id, or
    /// `{"config": {...}, "list": [...]}`).
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        if let Some(o) = v.as_object() {
            if o.contains_key("list") && o.keys().all(|k| k == "list" || k == "config") {
                if let Some(c) = o.get("config") {
                    self.configure(c)?;
                }
                return self.define(&o["list"]);
            }
        }
        let mut parsed = vec![];
        for d in def_list(v, "item")? {
            let id = d["id"].as_str().unwrap_or_default().to_string();
            let def: ItemDef = serde_json::from_value(d).map_err(|e| format!("item '{id}': {e}"))?;
            if !def.weight.is_finite() || def.weight < 0.0 {
                return Err(format!("item '{id}': weight must be 0 or more kg"));
            }
            if def.value < 0 {
                return Err(format!("item '{id}': value must be 0 or more"));
            }
            if let Some(s) = &def.slot {
                check_id(&format!("item '{id}' slot"), s)?;
            }
            for t in &def.tags {
                check_id(&format!("item '{id}' tag"), t)?;
            }
            parsed.push(def);
        }
        for d in parsed {
            self.defs.insert(d.id.clone(), d);
        }
        Ok(())
    }

    /// Change settings: `{"max_weight": 40, "max_slots": 20, "slots": ["hand", "body"]}` (keys optional).
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let o = v.as_object().ok_or("inventory settings must be an object")?;
        let mut c = self.config.clone();
        for (k, val) in o {
            match k.as_str() {
                "max_weight" => {
                    let w = val.as_f64().filter(|w| w.is_finite() && *w >= 0.0).ok_or("max_weight must be a number of kg, 0 or more (0 = unlimited)")?;
                    c.max_weight = w;
                }
                "max_slots" => c.max_slots = val.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("max_slots must be a whole number, 0 or more (0 = unlimited)")?,
                "slots" => {
                    let list: Vec<String> = serde_json::from_value(val.clone()).map_err(|_| "slots must be a list of slot names")?;
                    for s in &list {
                        check_id("slot", s)?;
                    }
                    c.slots = list;
                }
                _ => return Err(format!("unknown inventory setting '{k}' (known: max_weight, max_slots, slots)")),
            }
        }
        self.config = c;
        Ok(())
    }

    fn check_known(&self, item: &str) -> Result<(), String> {
        check_id("item", item)?;
        if !self.defs.is_empty() && !self.defs.contains_key(item) {
            return Err(unknown_id("item", item, self.defs.keys()));
        }
        Ok(())
    }

    pub fn weight_of(&self, item: &str) -> f64 {
        self.defs.get(item).map(|d| d.weight).unwrap_or(0.0)
    }

    /// Total kg carried.
    pub fn total_weight(&self) -> f64 {
        self.items.iter().map(|(k, n)| self.weight_of(k) * *n as f64).sum()
    }

    fn stack_size(&self, item: &str) -> u32 {
        match self.defs.get(item).map(|d| d.max_stack).unwrap_or(0) {
            0 => u32::MAX,
            n => n,
        }
    }

    /// Inventory slots in use.
    pub fn slots_used(&self) -> u32 {
        self.items.iter().fold(0u32, |a, (k, n)| a.saturating_add(n.div_ceil(self.stack_size(k))))
    }

    /// How many more of this item the player can carry (weight and slots).
    pub fn room_for(&self, item: &str) -> u32 {
        let w = self.weight_of(item);
        let by_weight = if self.config.max_weight <= 0.0 || w <= 0.0 {
            u32::MAX
        } else {
            let free = self.config.max_weight - self.total_weight();
            ((free + 1e-9) / w).floor().clamp(0.0, u32::MAX as f64) as u32
        };
        let by_slots = if self.config.max_slots == 0 {
            u32::MAX
        } else {
            let ms = self.stack_size(item);
            let c = self.count(item);
            let partial = if ms == u32::MAX || c.is_multiple_of(ms) { if c > 0 && ms == u32::MAX { u32::MAX } else { 0 } } else { ms - c % ms };
            let free = self.config.max_slots.saturating_sub(self.slots_used());
            partial.saturating_add(free.saturating_mul(ms))
        };
        by_weight.min(by_slots)
    }

    /// Give the player items. As many as fit are added; returns the new count. Errors on an
    /// unknown item (once items are defined) or when none fit.
    pub fn add(&mut self, item: &str, n: u32, o: &mut Out) -> Result<u32, String> {
        self.check_known(item)?;
        if n == 0 {
            return Ok(self.count(item));
        }
        let take = n.min(self.room_for(item));
        if take == 0 {
            o.event("inventory_full", json!({"item": item, "wanted": n, "added": 0, "weight": round2(self.total_weight()), "max_weight": self.config.max_weight}));
            return Err(format!(
                "inventory full: no room for '{item}' (carrying {:.1} of {} kg, {} of {} slots)",
                self.total_weight(),
                self.config.max_weight,
                self.slots_used(),
                if self.config.max_slots == 0 { "unlimited".to_string() } else { self.config.max_slots.to_string() }
            ));
        }
        let c = self.items.entry(item.to_string()).or_default();
        *c = c.saturating_add(take);
        let total = *c;
        o.event("item_added", json!({"item": item, "count": take, "total": total}));
        if take < n {
            o.event("inventory_full", json!({"item": item, "wanted": n, "added": take, "left_over": n - take}));
        }
        Ok(total)
    }

    /// Hand items over for a mission, a reward or an interaction: what does not fit waits and is
    /// delivered once there is room. Errors only on an unknown item.
    pub fn give(&mut self, item: &str, n: u32, o: &mut Out) -> Result<(), String> {
        self.check_known(item)?;
        let fits = n.min(self.room_for(item));
        if fits > 0 {
            self.add(item, fits, o)?;
        }
        if fits < n {
            let left = n - fits;
            let w = self.waiting.entry(item.to_string()).or_default();
            *w = w.saturating_add(left);
            let name = self.defs.get(item).map(|d| d.display_name().to_string()).unwrap_or(item.to_string());
            o.event("item_waiting", json!({"item": item, "count": left, "weight": round2(self.total_weight()), "max_weight": self.config.max_weight}));
            o.toast(format!("No room for {name}: drop, use or store something and it is yours"));
        }
        Ok(())
    }

    /// Take items back for a mission: from the bag, and from what still waits for room.
    pub fn take_back(&mut self, item: &str, n: u32, o: &mut Out) -> Result<(), String> {
        let short = n.saturating_sub(self.count(item));
        let waiting = self.waiting.get(item).copied().unwrap_or(0);
        if short == 0 || waiting < short {
            return self.remove(item, n, o);
        }
        if waiting == short {
            self.waiting.remove(item);
        } else {
            self.waiting.insert(item.to_string(), waiting - short);
        }
        if n > short { self.remove(item, n - short, o) } else { Ok(()) }
    }

    /// Hand over waiting items that fit now.
    pub fn deliver_waiting(&mut self, o: &mut Out) {
        if self.waiting.is_empty() {
            return;
        }
        for (item, n) in std::mem::take(&mut self.waiting) {
            let fits = if self.check_known(&item).is_ok() { n.min(self.room_for(&item)) } else { n };
            if fits > 0 {
                let _ = self.add(&item, fits, o);
            }
            if fits < n {
                self.waiting.insert(item, n - fits);
            }
        }
    }

    /// Take items from the player; errors if they carry fewer.
    pub fn remove(&mut self, item: &str, n: u32, o: &mut Out) -> Result<(), String> {
        self.take_raw(item, n)?;
        o.event("item_removed", json!({"item": item, "count": n, "total": self.count(item)}));
        Ok(())
    }

    fn take_raw(&mut self, item: &str, n: u32) -> Result<(), String> {
        let c = self.count(item);
        if c < n {
            return Err(format!("not enough '{item}': carrying {c}, need {n}"));
        }
        if c == n {
            self.items.remove(item);
            self.equipped.retain(|_, v| v != item);
        } else {
            self.items.insert(item.to_string(), c - n);
            // the same item in more slots than are left
            let mut left = c - n;
            self.equipped.retain(|_, v| {
                if v != item {
                    return true;
                }
                let keep = left > 0;
                left = left.saturating_sub(1);
                keep
            });
        }
        Ok(())
    }

    pub fn count(&self, item: &str) -> u32 {
        self.items.get(item).copied().unwrap_or(0)
    }

    pub fn is_illegal(&self, item: &str) -> bool {
        self.defs.get(item).is_some_and(|d| d.illegal)
    }

    /// Carried contraband (item, count).
    pub fn illegal_items(&self) -> Vec<(String, u32)> {
        self.items.iter().filter(|(k, _)| self.is_illegal(k)).map(|(k, n)| (k.clone(), *n)).collect()
    }

    /// Take away all carried contraband (for the police after an arrest or a search).
    pub fn confiscate_illegal(&mut self, o: &mut Out) -> Vec<(String, u32)> {
        let list = self.illegal_items();
        for (k, n) in &list {
            if self.take_raw(k, *n).is_ok() {
                o.event("item_removed", json!({"item": k, "count": n, "total": 0, "reason": "confiscated"}));
            }
        }
        if !list.is_empty() {
            o.event("items_confiscated", json!({"items": list.iter().map(|(k, n)| json!({"item": k, "count": n})).collect::<Vec<_>>()}));
        }
        list
    }

    /// Drop items at a position (the engine may spawn a pickup from the `item_dropped` event).
    pub fn drop_item(&mut self, item: &str, n: u32, pos: [f64; 3], o: &mut Out) -> Result<(), String> {
        self.remove(item, n, o)?;
        o.event("item_dropped", json!({"item": item, "count": n, "position": pos}));
        Ok(())
    }

    pub fn container_weight(&self, container: &str) -> f64 {
        self.containers.get(container).map(|c| c.iter().map(|(k, n)| self.weight_of(k) * *n as f64).sum()).unwrap_or(0.0)
    }

    pub fn container_count(&self, container: &str, item: &str) -> u32 {
        self.containers.get(container).and_then(|c| c.get(item)).copied().unwrap_or(0)
    }

    /// Set a container's weight limit in kg (0 = unlimited).
    pub fn set_container_capacity(&mut self, container: &str, kg: f64) {
        if kg > 0.0 && kg.is_finite() {
            self.container_capacity.insert(container.to_string(), kg);
        } else {
            self.container_capacity.remove(container);
        }
    }

    fn container_room(&self, container: &str, item: &str, n: u32) -> Result<(), String> {
        if let Some(cap) = self.container_capacity.get(container) {
            let after = self.container_weight(container) + self.weight_of(item) * n as f64;
            if after > cap + 1e-9 {
                return Err(format!("container '{container}' is full: {:.1} of {cap} kg used, {n} x '{item}' needs {:.1} kg more", self.container_weight(container), self.weight_of(item) * n as f64));
            }
        }
        Ok(())
    }

    /// Put items into a container directly (loot in a stash), not from the player.
    pub fn container_put(&mut self, container: &str, item: &str, n: u32) -> Result<u32, String> {
        check_id("container", container)?;
        self.check_known(item)?;
        self.container_room(container, item, n)?;
        let c = self.containers.entry(container.to_string()).or_default().entry(item.to_string()).or_default();
        *c = c.saturating_add(n);
        Ok(*c)
    }

    /// Take items out of a container directly (raids, theft), not into the player's pockets.
    pub fn container_take(&mut self, container: &str, item: &str, n: u32) -> Result<(), String> {
        let have = self.container_count(container, item);
        if have < n {
            return Err(format!("container '{container}' holds {have} '{item}', need {n}"));
        }
        if let Some(c) = self.containers.get_mut(container) {
            if have == n {
                c.remove(item);
            } else {
                c.insert(item.to_string(), have - n);
            }
            if c.is_empty() {
                self.containers.remove(container);
            }
        }
        Ok(())
    }

    /// Move items from the player into a container.
    pub fn store(&mut self, container: &str, item: &str, n: u32, o: &mut Out) -> Result<(), String> {
        check_id("container", container)?;
        if self.count(item) < n {
            return Err(format!("not enough '{item}': carrying {}, need {n}", self.count(item)));
        }
        // everything that can refuse comes before the item leaves the player's hands
        self.check_known(item)?;
        self.container_room(container, item, n)?;
        self.take_raw(item, n)?;
        self.container_put(container, item, n)?;
        o.event("item_stored", json!({"item": item, "count": n, "container": container}));
        Ok(())
    }

    /// Move items from a container to the player (all of them must fit).
    pub fn retrieve(&mut self, container: &str, item: &str, n: u32, o: &mut Out) -> Result<(), String> {
        let have = self.container_count(container, item);
        if have < n {
            let what = self.containers.get(container).map(|c| c.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default();
            return Err(format!("container '{container}' holds {have} '{item}', need {n} (it holds: {})", if what.is_empty() { "nothing" } else { &what }));
        }
        let room = self.room_for(item);
        if room < n {
            o.event("inventory_full", json!({"item": item, "wanted": n, "added": 0}));
            return Err(format!("inventory full: room for {room} '{item}', not {n}"));
        }
        self.container_take(container, item, n)?;
        let c = self.items.entry(item.to_string()).or_default();
        *c = c.saturating_add(n);
        o.event("item_retrieved", json!({"item": item, "count": n, "container": container, "total": *c}));
        Ok(())
    }

    /// Equip a carried item in a slot (its own `slot` unless one is given). Returns the slot.
    pub fn equip(&mut self, item: &str, slot: Option<&str>, o: &mut Out) -> Result<String, String> {
        if self.count(item) == 0 {
            return Err(format!("not carrying '{item}'"));
        }
        let slot = match slot.map(|s| s.to_string()).or_else(|| self.defs.get(item).and_then(|d| d.slot.clone())) {
            Some(s) => s,
            None => return Err(format!("'{item}' has no equipment slot; pass one of: {}", self.config.slots.join(", "))),
        };
        if !self.config.slots.contains(&slot) {
            return Err(unknown_id("slot", &slot, self.config.slots.iter()));
        }
        // one item cannot be in two slots unless the player carries two
        let elsewhere: Vec<String> = self.equipped.iter().filter(|(s, v)| *v == item && **s != slot).map(|(s, _)| s.clone()).collect();
        if !elsewhere.is_empty() && self.count(item) as usize <= elsewhere.len() {
            for s in elsewhere {
                self.equipped.remove(&s);
                o.event("item_unequipped", json!({"item": item, "slot": s}));
            }
        }
        if let Some(old) = self.equipped.insert(slot.clone(), item.to_string()) {
            if old != item {
                o.event("item_unequipped", json!({"item": old, "slot": slot}));
            }
        }
        o.event("item_equipped", json!({"item": item, "slot": slot}));
        Ok(slot)
    }

    pub fn unequip(&mut self, slot: &str, o: &mut Out) -> Result<String, String> {
        match self.equipped.remove(slot) {
            Some(item) => {
                o.event("item_unequipped", json!({"item": item, "slot": slot}));
                Ok(item)
            }
            None => Err(format!("nothing equipped in slot '{slot}'")),
        }
    }

    pub fn summary(&self) -> Value {
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|(k, n)| {
                let d = self.defs.get(k);
                json!({"id": k, "name": d.map(|d| d.display_name()).unwrap_or(k), "count": n,
                       "category": d.map(|d| d.category.as_str()).unwrap_or(""), "illegal": d.is_some_and(|d| d.illegal)})
            })
            .collect();
        let containers: BTreeMap<&String, u32> = self.containers.iter().map(|(k, c)| (k, c.values().sum())).collect();
        json!({
            "items": items,
            "weight": round2(self.total_weight()),
            "max_weight": self.config.max_weight,
            "slots_used": self.slots_used(),
            "max_slots": self.config.max_slots,
            "equipped": self.equipped,
            "containers": containers,
            "waiting": self.waiting,
        })
    }
}

/// Use one carried item: removes it if it is consumed, raises `item_used` and runs its actions.
pub fn use_item(g: &mut Gameplay, item: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    if g.inventory.count(item) == 0 {
        g.inventory.check_known(item)?;
        return Err(format!("not carrying '{item}'"));
    }
    let def = g.inventory.defs.get(item).cloned().ok_or_else(|| format!("'{item}' has no item definition, so it has no use"))?;
    if def.use_actions.is_empty() && !def.consumed_on_use {
        return Err(format!("'{item}' cannot be used (it has no use_actions)"));
    }
    if def.consumed_on_use {
        g.inventory.remove(item, 1, out)?;
    }
    out.event("item_used", json!({"item": item, "consumed": def.consumed_on_use}));
    g.run_actions(&def.use_actions, view, out);
    Ok(json!({"item": item, "consumed": def.consumed_on_use, "left": g.inventory.count(item)}))
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

// ---------------------------------------------------------------------------------------------
// Helpers shared by the systems of this framework (economy, property, progression use them).

/// Definitions given as a list of objects with an `id`, or an object keyed by id. Returns each
/// definition as an object with its `id` set and checked.
pub fn def_list(v: &Value, what: &str) -> Result<Vec<Value>, String> {
    let mut out = vec![];
    match v {
        Value::Array(a) => {
            for (i, d) in a.iter().enumerate() {
                let id = d.get("id").and_then(|x| x.as_str()).ok_or_else(|| format!("{what} #{i}: needs an \"id\" (a list of {what} objects with ids, or an object keyed by id)"))?;
                check_id(what, id)?;
                if !d.is_object() {
                    return Err(format!("{what} '{id}' must be an object"));
                }
                out.push(d.clone());
            }
        }
        Value::Object(m) => {
            for (id, d) in m {
                check_id(what, id)?;
                let mut d = d.clone();
                let o = d.as_object_mut().ok_or_else(|| format!("{what} '{id}' must be an object"))?;
                match o.get("id") {
                    None => {
                        o.insert("id".into(), Value::String(id.clone()));
                    }
                    Some(x) if x.as_str() == Some(id.as_str()) => {}
                    Some(x) => return Err(format!("{what} '{id}' has a different id field {x}")),
                }
                out.push(d);
            }
        }
        _ => return Err(format!("{what}s must be a list of objects with an \"id\", or an object keyed by id")),
    }
    Ok(out)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The closest known id, if one is close enough to be a typo.
pub fn closest<'a, I: IntoIterator<Item = &'a String>>(id: &str, known: I) -> Option<&'a String> {
    let lower = id.to_lowercase();
    let limit = (id.len() / 3).max(2);
    known
        .into_iter()
        .map(|k| (edit_distance(&lower, &k.to_lowercase()), k))
        .filter(|(d, k)| *d <= limit || k.to_lowercase().contains(&lower) || lower.contains(&k.to_lowercase()))
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

/// "no item 'pistl' (did you mean 'pistol'?; items: knife, pistol, ...)"
pub fn unknown_id<'a, I: IntoIterator<Item = &'a String> + Clone>(what: &str, id: &str, known: I) -> String {
    let list: Vec<&String> = known.clone().into_iter().collect();
    let mut s = format!("no {what} '{id}'");
    if let Some(c) = closest(id, known) {
        s.push_str(&format!(" (did you mean '{c}'?)"));
    }
    if list.is_empty() {
        s.push_str(&format!("; no {what}s are defined"));
    } else {
        let shown: Vec<&str> = list.iter().take(20).map(|s| s.as_str()).collect();
        s.push_str(&format!("; {what}s: {}{}", shown.join(", "), if list.len() > 20 { ", ..." } else { "" }));
    }
    s
}

/// A required string parameter.
pub fn arg_str<'a>(p: &'a Value, k: &str) -> Result<&'a str, String> {
    p.get(k).and_then(|v| v.as_str()).ok_or_else(|| format!("missing string parameter '{k}'"))
}

pub fn arg_opt_str<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

/// A whole-number count parameter (default when missing), at least `min`.
pub fn arg_u32(p: &Value, k: &str, default: u32, min: u32) -> Result<u32, String> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let n = v.as_u64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0).map(|f| f as u64));
            match n.and_then(|n| u32::try_from(n).ok()) {
                Some(n) if n >= min => Ok(n),
                _ => Err(format!("'{k}' must be a whole number from {min} up")),
            }
        }
    }
}

pub fn arg_i64(p: &Value, k: &str) -> Result<i64, String> {
    let v = p.get(k).ok_or_else(|| format!("missing number parameter '{k}'"))?;
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.is_finite() && f.fract() == 0.0).map(|f| f as i64)).ok_or_else(|| format!("'{k}' must be a whole number"))
}

pub fn arg_f64(p: &Value, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| v.as_f64()).filter(|f| f.is_finite())
}

pub fn arg_bool(p: &Value, k: &str) -> bool {
    p.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "inventory_state", doc: "What the player carries, its weight against the limit, equipped items and the containers that hold items.", params: &[], returns: "{items: [{id, name, count, category, illegal}], weight, max_weight, slots_used, max_slots, equipped: {slot: item}, containers: {id: count}, waiting: {item: count}}" },
        OpSpec {
            name: "inventory_add",
            doc: "Give the player items. As many as fit the carry limit are added; an `inventory_full` event reports the rest.",
            params: const { &[p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)")] },
            returns: "{item, count}",
        },
        OpSpec {
            name: "inventory_remove",
            doc: "Take items from the player. Fails if they carry fewer.",
            params: const { &[p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)")] },
            returns: "{item, count}",
        },
        OpSpec {
            name: "inventory_use",
            doc: "Use one carried item: runs its use_actions and removes it if it is consumed on use.",
            params: const { &[p("item", "str", true, "Item id")] },
            returns: "{item, consumed, left}",
        },
        OpSpec {
            name: "inventory_drop",
            doc: "Drop carried items at the player's position (raises `item_dropped`, which the engine may turn into a pickup).",
            params: const { &[p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)")] },
            returns: "{item, count}",
        },
        OpSpec {
            name: "inventory_equip",
            doc: "Equip a carried item in an equipment slot (the item's own slot unless one is given).",
            params: const { &[p("item", "str", true, "Item id"), p("slot", "str", false, "Slot name (hand, body, head...)")] },
            returns: "{item, slot}",
        },
        OpSpec { name: "inventory_unequip", doc: "Empty an equipment slot (the item stays in the inventory).", params: const { &[p("slot", "str", true, "Slot name")] }, returns: "{item, slot}" },
        OpSpec {
            name: "inventory_store",
            doc: "Move carried items into a named container (a stash, car trunk or safehouse locker). Containers are created on first use.",
            params: const { &[p("container", "str", true, "Container id"), p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)")] },
            returns: "{container, item, count}",
        },
        OpSpec {
            name: "inventory_retrieve",
            doc: "Move items from a named container to the player. All of them must fit the carry limit.",
            params: const { &[p("container", "str", true, "Container id"), p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)")] },
            returns: "{container, item, count}",
        },
        OpSpec {
            name: "inventory_container",
            doc: "What a named container holds, and its weight and capacity.",
            params: const { &[p("container", "str", true, "Container id")] },
            returns: "{container, items: {item: count}, weight, capacity}",
        },
        OpSpec {
            name: "inventory_container_add",
            doc: "Put items straight into a container (loot in a stash, goods in a trunk) without the player. Optionally set its weight capacity.",
            params: const { &[p("container", "str", true, "Container id"), p("item", "str", false, "Item id"), p("count", "int", false, "How many (default 1)"), p("capacity", "num", false, "Weight limit in kg (0 = unlimited)")] },
            returns: "{container, items: {item: count}}",
        },
        OpSpec {
            name: "inventory_items",
            doc: "The item definitions, optionally only one category or tag.",
            params: const { &[p("category", "str", false, "Only this category"), p("tag", "str", false, "Only items with this tag")] },
            returns: "[{id, name, category, weight, value, illegal, slot, usable}]",
        },
        OpSpec {
            name: "inventory_define",
            doc: "Add or replace item definitions (a list of objects with ids, or an object keyed by id). See the inventory module docs for the fields.",
            params: const { &[p("items", "any", true, "Item definitions")] },
            returns: "{defined: n}",
        },
        OpSpec {
            name: "inventory_configure",
            doc: "Change inventory settings: carry limit in kg (0 = unlimited), slot limit (0 = unlimited) and equipment slot names.",
            params: const { &[p("max_weight", "num", false, "Carry limit in kg"), p("max_slots", "int", false, "Inventory slots"), p("slots", "arr", false, "Equipment slot names")] },
            returns: "{max_weight, max_slots, slots}",
        },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "inventory_state" => Ok(g.inventory.summary()),
        "inventory_add" => {
            let item = arg_str(p, "item")?;
            let n = arg_u32(p, "count", 1, 1)?;
            let total = g.inventory.add(item, n, o)?;
            Ok(json!({"item": item, "count": total}))
        }
        "inventory_remove" => {
            let item = arg_str(p, "item")?;
            g.inventory.remove(item, arg_u32(p, "count", 1, 1)?, o)?;
            Ok(json!({"item": item, "count": g.inventory.count(item)}))
        }
        "inventory_use" => use_item(g, arg_str(p, "item")?, v, o),
        "inventory_drop" => {
            let item = arg_str(p, "item")?;
            g.inventory.drop_item(item, arg_u32(p, "count", 1, 1)?, v.player_pos, o)?;
            Ok(json!({"item": item, "count": g.inventory.count(item)}))
        }
        "inventory_equip" => {
            let item = arg_str(p, "item")?;
            let slot = g.inventory.equip(item, arg_opt_str(p, "slot"), o)?;
            Ok(json!({"item": item, "slot": slot}))
        }
        "inventory_unequip" => {
            let slot = arg_str(p, "slot")?;
            let item = g.inventory.unequip(slot, o)?;
            Ok(json!({"item": item, "slot": slot}))
        }
        "inventory_store" | "inventory_retrieve" => {
            let c = arg_str(p, "container")?;
            let item = arg_str(p, "item")?;
            let n = arg_u32(p, "count", 1, 1)?;
            if op == "inventory_store" {
                g.inventory.store(c, item, n, o)?;
            } else {
                g.inventory.retrieve(c, item, n, o)?;
            }
            Ok(json!({"container": c, "item": item, "count": n}))
        }
        "inventory_container" => {
            let c = arg_str(p, "container")?;
            Ok(json!({"container": c, "items": g.inventory.containers.get(c).cloned().unwrap_or_default(),
                      "weight": round2(g.inventory.container_weight(c)), "capacity": g.inventory.container_capacity.get(c).copied().unwrap_or(0.0)}))
        }
        "inventory_container_add" => {
            let c = arg_str(p, "container")?;
            check_id("container", c)?;
            if let Some(cap) = arg_f64(p, "capacity") {
                g.inventory.set_container_capacity(c, cap);
            }
            if let Some(item) = arg_opt_str(p, "item") {
                g.inventory.container_put(c, item, arg_u32(p, "count", 1, 1)?)?;
            }
            Ok(json!({"container": c, "items": g.inventory.containers.get(c).cloned().unwrap_or_default()}))
        }
        "inventory_items" => {
            let cat = arg_opt_str(p, "category");
            let tag = arg_opt_str(p, "tag");
            let list: Vec<Value> = g
                .inventory
                .defs
                .values()
                .filter(|d| cat.is_none_or(|c| d.category == c) && tag.is_none_or(|t| d.has_tag(t)))
                .map(|d| json!({"id": d.id, "name": d.display_name(), "category": d.category, "weight": d.weight, "value": d.value,
                                "illegal": d.illegal, "slot": d.slot, "usable": !d.use_actions.is_empty() || d.consumed_on_use}))
                .collect();
            Ok(json!(list))
        }
        "inventory_define" => {
            let items = p.get("items").ok_or("missing parameter 'items'")?;
            let before = g.inventory.defs.len();
            g.inventory.define(items)?;
            Ok(json!({"defined": def_list(items, "item").map(|l| l.len()).unwrap_or(0), "new": g.inventory.defs.len() - before}))
        }
        "inventory_configure" => {
            let mut cfg = serde_json::Map::new();
            for k in ["max_weight", "max_slots", "slots"] {
                if let Some(x) = p.get(k).filter(|x| !x.is_null()) {
                    cfg.insert(k.into(), x.clone());
                }
            }
            g.inventory.configure(&Value::Object(cfg))?;
            Ok(serde_json::to_value(&g.inventory.config).unwrap_or_default())
        }
        _ => Err(format!("no inventory operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> Value {
        json!([
            {"id": "medkit", "name": "Med Kit", "category": "consumable", "weight": 0.5, "max_stack": 5, "value": 60,
             "consumed_on_use": true, "use_actions": [{"do": "set", "var": "healed", "value": true}]},
            {"id": "lockpick", "category": "tool", "weight": 0.1, "value": 20, "illegal": true},
            {"id": "brick", "category": "junk", "weight": 10},
            {"id": "vest", "category": "clothing", "weight": 4, "value": 400, "slot": "body"}
        ])
    }

    fn inv() -> Inventory {
        let mut i = Inventory::default();
        i.define(&defs()).unwrap();
        i
    }

    #[test]
    fn defines_from_list_or_map_and_reports_errors() {
        let i = inv();
        assert_eq!(i.defs.len(), 4);
        assert!(i.defs["medkit"].consumed_on_use);
        let mut j = Inventory::default();
        j.define(&json!({"gold": {"value": 100, "category": "valuable"}})).unwrap();
        assert_eq!(j.defs["gold"].id, "gold");
        let e = Inventory::default().define(&json!([{"id": "x", "wieght": 1}])).unwrap_err();
        assert!(e.contains("item 'x'") && e.contains("wieght"), "{e}");
        assert!(Inventory::default().define(&json!([{"name": "no id"}])).unwrap_err().contains("id"));
        assert!(Inventory::default().define(&json!([{"id": "bad id!"}])).is_err());
        assert!(Inventory::default().define(&json!([{"id": "x", "weight": -1}])).is_err());
        // wrapper form with settings
        let mut k = Inventory::default();
        k.define(&json!({"config": {"max_weight": 0}, "list": [{"id": "a"}]})).unwrap();
        assert_eq!(k.config.max_weight, 0.0);
        assert!(k.defs.contains_key("a"));
    }

    #[test]
    fn unknown_items_free_until_defined_then_did_you_mean() {
        let mut o = Out::default();
        let mut i = Inventory::default();
        assert_eq!(i.add("anything", 3, &mut o).unwrap(), 3);
        let mut i = inv();
        let e = i.add("medkti", 1, &mut o).unwrap_err();
        assert!(e.contains("did you mean 'medkit'"), "{e}");
    }

    #[test]
    fn weight_limit_and_stacks() {
        let mut o = Out::default();
        let mut i = inv();
        assert_eq!(i.add("brick", 5, &mut o).unwrap(), 3); // 30 kg limit
        assert!(o.events.iter().any(|e| e.kind == "inventory_full" && e.data["left_over"] == 2));
        assert!(i.add("brick", 1, &mut o).is_err());
        i.remove("brick", 3, &mut o).unwrap();
        assert_eq!(i.count("brick"), 0);
        assert!(i.remove("brick", 1, &mut o).unwrap_err().contains("not enough"));
        // slots: max_stack 5 medkits per slot
        i.configure(&json!({"max_slots": 2, "max_weight": 0})).unwrap();
        assert_eq!(i.add("medkit", 12, &mut o).unwrap(), 10);
        assert_eq!(i.slots_used(), 2);
        // unlimited weight
        i.configure(&json!({"max_slots": 0})).unwrap();
        assert_eq!(i.add("brick", 50, &mut o).unwrap(), 50);
        assert!(i.configure(&json!({"max_wieght": 1})).is_err());
    }

    #[test]
    fn use_runs_actions_and_consumes() {
        let mut g = Gameplay::default();
        g.inventory.define(&defs()).unwrap();
        let mut o = Out::default();
        let v = WorldView::empty();
        g.inventory.add("medkit", 2, &mut o).unwrap();
        let r = use_item(&mut g, "medkit", &v, &mut o).unwrap();
        assert_eq!(r["left"], 1);
        assert!(g.flag("healed"));
        assert!(o.events.iter().any(|e| e.kind == "item_used"));
        g.inventory.add("brick", 1, &mut o).unwrap();
        assert!(use_item(&mut g, "brick", &v, &mut o).unwrap_err().contains("cannot be used"));
        assert!(use_item(&mut g, "vest", &v, &mut o).unwrap_err().contains("not carrying"));
    }

    #[test]
    fn containers_and_equipment() {
        let mut o = Out::default();
        let mut i = inv();
        i.add("lockpick", 4, &mut o).unwrap();
        i.store("stash.1", "lockpick", 3, &mut o).unwrap();
        assert_eq!(i.count("lockpick"), 1);
        assert_eq!(i.container_count("stash.1", "lockpick"), 3);
        assert!(i.retrieve("stash.1", "lockpick", 5, &mut o).is_err());
        i.retrieve("stash.1", "lockpick", 3, &mut o).unwrap();
        assert!(!i.containers.contains_key("stash.1"));
        i.set_container_capacity("trunk", 5.0);
        assert!(i.container_put("trunk", "brick", 1).unwrap_err().contains("full"));
        // equip
        i.add("vest", 1, &mut o).unwrap();
        assert_eq!(i.equip("vest", None, &mut o).unwrap(), "body");
        assert!(i.equip("lockpick", None, &mut o).unwrap_err().contains("no equipment slot"));
        assert!(i.equip("lockpick", Some("hnd"), &mut o).unwrap_err().contains("did you mean 'hand'"));
        i.remove("vest", 1, &mut o).unwrap();
        assert!(i.equipped.is_empty());
    }

    #[test]
    fn confiscates_contraband() {
        let mut o = Out::default();
        let mut i = inv();
        i.add("lockpick", 2, &mut o).unwrap();
        i.add("medkit", 1, &mut o).unwrap();
        let taken = i.confiscate_illegal(&mut o);
        assert_eq!(taken, vec![("lockpick".to_string(), 2)]);
        assert_eq!(i.count("medkit"), 1);
        assert!(o.events.iter().any(|e| e.kind == "items_confiscated"));
    }

    #[test]
    fn save_round_trip() {
        let mut o = Out::default();
        let mut i = inv();
        i.add("medkit", 2, &mut o).unwrap();
        i.add("vest", 1, &mut o).unwrap();
        i.equip("vest", None, &mut o).unwrap();
        i.container_put("stash", "lockpick", 3).unwrap();
        let v = serde_json::to_value(&i).unwrap();
        let back: Inventory = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        assert_eq!(back.defs["medkit"], i.defs["medkit"]);
        let old: Inventory = serde_json::from_value(json!({"items": {"a": 1}})).unwrap();
        assert_eq!(old.config.max_weight, 30.0);
    }

    #[test]
    fn ops_dispatch() {
        let mut g = Gameplay::default();
        let v = WorldView::empty();
        let mut o = Out::default();
        g.call_op("inventory_define", &json!({"items": defs()}), &v, &mut o).unwrap();
        g.call_op("inventory_add", &json!({"item": "medkit", "count": 2}), &v, &mut o).unwrap();
        let r = g.call_op("inventory_use", &json!({"item": "medkit"}), &v, &mut o).unwrap();
        assert_eq!(r["left"], 1);
        assert!(g.call_op("inventory_add", &json!({"item": "medkit", "count": 0}), &v, &mut o).is_err());
        let s = g.call_op("inventory_state", &json!({}), &v, &mut o).unwrap();
        assert_eq!(s["items"][0]["id"], "medkit");
        let l = g.call_op("inventory_items", &json!({"category": "tool"}), &v, &mut o).unwrap();
        assert_eq!(l.as_array().unwrap().len(), 1);
        for op in ops() {
            assert!(op.name.starts_with("inventory_"));
        }
    }
}
