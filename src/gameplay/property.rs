//! Properties and businesses the player can own: safehouses, garages, apartments, clubs, car
//! washes, drug labs. A property can earn money every game day (kept in the property until the
//! player collects it), cost upkeep, store items in an inventory container, park vehicles, take
//! upgrades, and be raided.
//!
//! Defined in the `properties` key of the gameplay definitions (a list of objects with an `id`, or
//! an object keyed by id):
//!
//! ```json
//! {"properties": [
//!   {"id": "safehouse_docks", "name": "Docks Safehouse", "kind": "safehouse", "price": 25000,
//!    "position": [300, 0, 120], "radius": 8, "storage": "safehouse_docks.locker", "storage_kg": 200},
//!   {"id": "carwash", "name": "Bubbles Car Wash", "kind": "business", "price": 80000,
//!    "income_per_day": 1500, "upkeep_per_day": 200, "max_stored": 10000, "requires": {"mission": "intro", "state": "done"},
//!    "raid_heat": 100, "heat_decay_per_day": 20, "raid_loss": 0.5,
//!    "upgrades": [{"id": "wax", "name": "Hot Wax Line", "price": 20000, "income_bonus": 500,
//!                  "actions": [{"do": "toast", "text": "Business is booming"}]}]},
//!   {"id": "garage_east", "kind": "garage", "price": 15000, "capacity": 4}
//! ]}
//! ```
//!
//! Fields (all optional except `id`): `name`, `kind` (safehouse, garage, business, apartment or
//! any word), `description`, `price`, `position` and `radius` (collecting income, storage and
//! parking need the player within `radius` unless the operation passes `remote`; buying does too
//! when `buy_on_site` is true), `income_per_day`, `upkeep_per_day` (paid from the player's money,
//! or from the stored income when they cannot pay), `max_stored` (cap on uncollected income;
//! default 7 days of income, 0 = no cap), `capacity` (vehicle slots), `storage` (an inventory
//! container id) and `storage_kg` (its weight limit), `sell_fraction` (part of the price and
//! upgrades paid back on sale, default 0.5), `requires` (a condition to buy), `on_buy` (actions),
//! `upgrades` (`{id, name, price, income_bonus, upkeep_bonus, capacity_bonus, requires, actions}`),
//! and the raid settings `raid_heat` (heat at which the place is raided by itself; 0 = never),
//! `heat_decay_per_day` and `raid_loss` (fraction of stored income and stored items a raid takes,
//! default 0.5).
//!
//! Game days follow the economy's game-hour clock (see `economy`): income and upkeep are settled
//! for every full 24 game hours since the property was acquired.
//!
//! Events: `property_bought`, `property_purchase_failed`, `property_sold`, `property_acquired`,
//! `property_lost`, `property_income`, `property_upkeep_unpaid`, `property_collected`,
//! `property_upgraded`, `property_raided`, `vehicle_stored`, `vehicle_retrieved`.

use super::inventory::{arg_bool, arg_f64, arg_str, arg_u32, def_list, unknown_id, Inventory};
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Most game days settled at once (a long time skip).
const MAX_DAYS_AT_ONCE: f64 = 60.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Upgrade {
    pub id: String,
    pub name: String,
    pub description: String,
    pub price: i64,
    /// Extra income per game day.
    pub income_bonus: i64,
    pub upkeep_bonus: i64,
    /// Extra vehicle slots.
    pub capacity_bonus: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    /// Run once when bought.
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PropertyDef {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub price: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    pub radius: f64,
    /// Must the player be there to buy it?
    pub buy_on_site: bool,
    pub income_per_day: i64,
    pub upkeep_per_day: i64,
    /// Cap on uncollected income (None = 7 days of income, 0 = no cap).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_stored: Option<i64>,
    /// Vehicle slots.
    pub capacity: u32,
    /// Inventory container id for the property's storage ("" = none).
    pub storage: String,
    /// Weight limit of the storage in kg (0 = unlimited).
    pub storage_kg: f64,
    pub sell_fraction: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    pub on_buy: Vec<Action>,
    pub upgrades: Vec<Upgrade>,
    /// Heat at which the property is raided by itself (0 = never).
    pub raid_heat: f64,
    pub heat_decay_per_day: f64,
    /// Fraction of stored income and stored items a raid takes.
    pub raid_loss: f64,
}

impl Default for PropertyDef {
    fn default() -> Self {
        PropertyDef {
            id: String::new(),
            name: String::new(),
            kind: String::new(),
            description: String::new(),
            price: 0,
            position: None,
            radius: 10.0,
            buy_on_site: false,
            income_per_day: 0,
            upkeep_per_day: 0,
            max_stored: None,
            capacity: 0,
            storage: String::new(),
            storage_kg: 0.0,
            sell_fraction: 0.5,
            requires: None,
            on_buy: vec![],
            upgrades: vec![],
            raid_heat: 0.0,
            heat_decay_per_day: 0.0,
            raid_loss: 0.5,
        }
    }
}

impl PropertyDef {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }
    pub fn upgrade(&self, id: &str) -> Option<&Upgrade> {
        self.upgrades.iter().find(|u| u.id == id)
    }
}

/// The running state of one owned property.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropState {
    /// Uncollected income.
    pub stored: i64,
    pub upgrades: BTreeSet<String>,
    /// Game hour up to which income and upkeep are settled.
    pub settled: f64,
    pub heat: f64,
    pub vehicles: Vec<String>,
    pub raids: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Properties {
    pub defs: BTreeMap<String, PropertyDef>,
    pub owned: BTreeSet<String>,
    pub state: BTreeMap<String, PropState>,
    /// The economy's game-hour clock as last seen.
    pub clock: f64,
}

impl Properties {
    pub fn define(&mut self, v: &Value) -> Result<(), String> {
        let mut parsed = vec![];
        for d in def_list(v, "property")? {
            let id = d["id"].as_str().unwrap_or_default().to_string();
            let def: PropertyDef = serde_json::from_value(d).map_err(|e| format!("property '{id}': {e}"))?;
            let bad = |what: &str| Err(format!("property '{id}': {what}"));
            if def.price < 0 || def.income_per_day < 0 || def.upkeep_per_day < 0 || def.max_stored.is_some_and(|m| m < 0) {
                return bad("price, income_per_day, upkeep_per_day and max_stored must be 0 or more");
            }
            if !(def.radius.is_finite() && def.radius > 0.0) {
                return bad("radius must be more than 0 metres");
            }
            if !(0.0..=1.0).contains(&def.sell_fraction) || !(0.0..=1.0).contains(&def.raid_loss) {
                return bad("sell_fraction and raid_loss must be between 0 and 1");
            }
            if !(def.raid_heat >= 0.0 && def.heat_decay_per_day >= 0.0 && def.storage_kg >= 0.0) {
                return bad("raid_heat, heat_decay_per_day and storage_kg must be 0 or more");
            }
            if !def.storage.is_empty() {
                check_id(&format!("property '{id}' storage"), &def.storage)?;
            }
            let mut seen = BTreeSet::new();
            for u in &def.upgrades {
                check_id(&format!("property '{id}' upgrade"), &u.id)?;
                if !seen.insert(u.id.as_str()) {
                    return bad(&format!("upgrade '{}' is listed twice", u.id));
                }
                if u.price < 0 {
                    return bad(&format!("upgrade '{}': price must be 0 or more", u.id));
                }
            }
            parsed.push(def);
        }
        for d in parsed {
            self.defs.insert(d.id.clone(), d);
        }
        Ok(())
    }

    fn check_known(&self, id: &str) -> Result<(), String> {
        check_id("property", id)?;
        if !self.defs.is_empty() && !self.defs.contains_key(id) {
            return Err(unknown_id("property", id, self.defs.keys()));
        }
        Ok(())
    }

    /// Hand a property over for free (`{"do": "property"}` actions), or take it away. While no
    /// properties are defined any id works (prototyping).
    pub fn set_owned(&mut self, id: &str, on: bool, o: &mut Out) -> Result<(), String> {
        self.check_known(id)?;
        if on {
            if self.owned.insert(id.to_string()) {
                self.state.insert(id.to_string(), PropState { settled: self.clock, ..Default::default() });
                o.event("property_acquired", json!({"property": id}));
            }
        } else if self.owned.remove(id) {
            self.state.remove(id);
            o.event("property_lost", json!({"property": id}));
        }
        Ok(())
    }

    pub fn owns(&self, id: &str) -> bool {
        self.owned.contains(id)
    }

    /// Income per game day with upgrades.
    pub fn income_per_day(&self, id: &str) -> i64 {
        let (Some(d), st) = (self.defs.get(id), self.state.get(id)) else { return 0 };
        st.map(|s| s.upgrades.iter().filter_map(|u| d.upgrade(u)).fold(d.income_per_day, |a, u| a.saturating_add(u.income_bonus))).unwrap_or(d.income_per_day).max(0)
    }

    pub fn upkeep_per_day(&self, id: &str) -> i64 {
        let (Some(d), st) = (self.defs.get(id), self.state.get(id)) else { return 0 };
        st.map(|s| s.upgrades.iter().filter_map(|u| d.upgrade(u)).fold(d.upkeep_per_day, |a, u| a.saturating_add(u.upkeep_bonus))).unwrap_or(d.upkeep_per_day).max(0)
    }

    /// Vehicle slots with upgrades.
    pub fn capacity(&self, id: &str) -> u32 {
        let (Some(d), st) = (self.defs.get(id), self.state.get(id)) else { return 0 };
        st.map(|s| s.upgrades.iter().filter_map(|u| d.upgrade(u)).fold(d.capacity, |a, u| a.saturating_add(u.capacity_bonus))).unwrap_or(d.capacity)
    }

    fn max_stored(&self, id: &str) -> i64 {
        match self.defs.get(id).and_then(|d| d.max_stored) {
            Some(0) => i64::MAX,
            Some(m) => m,
            None => self.income_per_day(id).saturating_mul(7),
        }
    }

    /// Add heat (police attention) to a property; at its `raid_heat` it is raided on the next tick.
    pub fn add_heat(&mut self, id: &str, amount: f64) -> Result<f64, String> {
        if !self.owns(id) {
            return Err(format!("you do not own '{id}'"));
        }
        let st = self.state.entry(id.to_string()).or_default();
        st.heat = (st.heat + amount).clamp(0.0, 1e6);
        Ok(st.heat)
    }

    /// Park a vehicle (any id the engine uses) in a garage.
    pub fn park(&mut self, id: &str, vehicle: &str, o: &mut Out) -> Result<usize, String> {
        if !self.owns(id) {
            return Err(format!("you do not own '{id}'"));
        }
        let cap = self.capacity(id) as usize;
        let st = self.state.entry(id.to_string()).or_default();
        if st.vehicles.iter().any(|v| v == vehicle) {
            return Err(format!("'{vehicle}' is already parked at '{id}'"));
        }
        if st.vehicles.len() >= cap {
            return Err(format!("'{id}' is full ({cap} vehicle slots)"));
        }
        st.vehicles.push(vehicle.to_string());
        o.event("vehicle_stored", json!({"property": id, "vehicle": vehicle}));
        Ok(st.vehicles.len())
    }

    pub fn unpark(&mut self, id: &str, vehicle: &str, o: &mut Out) -> Result<(), String> {
        let st = self.state.get_mut(id).filter(|_| self.owned.contains(id)).ok_or_else(|| format!("you do not own '{id}'"))?;
        let before = st.vehicles.len();
        st.vehicles.retain(|v| v != vehicle);
        if st.vehicles.len() == before {
            return Err(format!("'{vehicle}' is not parked at '{id}' (parked: {})", st.vehicles.join(", ")));
        }
        o.event("vehicle_retrieved", json!({"property": id, "vehicle": vehicle}));
        Ok(())
    }

    /// Settle income and upkeep for every full game day, cool heat down, raid hot properties.
    pub fn tick(&mut self, _dt: f64, _v: &WorldView, g: &mut Gameplay, o: &mut Out) {
        let now = g.economy.game_hours();
        let dh = (now - self.clock).max(0.0);
        self.clock = now;
        if self.owned.is_empty() {
            return;
        }
        let ids: Vec<String> = self.owned.iter().filter(|id| self.defs.contains_key(*id)).cloned().collect();
        for id in ids {
            let (income, upkeep, cap) = (self.income_per_day(&id), self.upkeep_per_day(&id), self.max_stored(&id));
            let def = &self.defs[&id];
            let (decay, raid_heat, raid_loss) = (def.heat_decay_per_day, def.raid_heat, def.raid_loss);
            if !def.storage.is_empty() && g.inventory.container_capacity.get(&def.storage).copied().unwrap_or(0.0) != def.storage_kg {
                g.inventory.set_container_capacity(&def.storage, def.storage_kg);
            }
            let st = self.state.entry(id.clone()).or_insert_with(|| PropState { settled: now, ..Default::default() });
            if st.settled > now {
                st.settled = now; // clock went back (new game with old state)
            }
            st.heat = (st.heat - decay * dh / 24.0).max(0.0);
            let elapsed = now - st.settled;
            if elapsed >= 24.0 {
                let days = (elapsed / 24.0).floor().min(MAX_DAYS_AT_ONCE);
                st.settled = if days >= MAX_DAYS_AT_ONCE { now } else { st.settled + days * 24.0 };
                let days = days as i64;
                let earned = income.saturating_mul(days);
                st.stored = st.stored.saturating_add(earned).min(cap.max(st.stored));
                let due = upkeep.saturating_mul(days);
                if due > 0 && g.economy.add_money(-due, &format!("upkeep: {id}"), o).is_err() {
                    // pay what the stored income covers
                    if st.stored >= due {
                        st.stored -= due;
                    } else {
                        let short = due - st.stored;
                        st.stored = 0;
                        o.event("property_upkeep_unpaid", json!({"property": id, "amount": short}));
                    }
                }
                o.event("property_income", json!({"property": id, "days": days, "income": earned, "upkeep": due, "stored": st.stored}));
            }
            if raid_heat > 0.0 && st.heat >= raid_heat {
                st.heat = 0.0;
                raid_inner(self, &mut g.inventory, &id, raid_loss, "heat", o);
            }
        }
    }

    pub fn summary(&self) -> Value {
        let owned: Vec<Value> = self
            .owned
            .iter()
            .map(|id| {
                let d = self.defs.get(id);
                let st = self.state.get(id).cloned().unwrap_or_default();
                json!({"id": id, "name": d.map(|d| d.display_name()).unwrap_or(id), "kind": d.map(|d| d.kind.as_str()).unwrap_or(""),
                       "stored": st.stored, "income_per_day": self.income_per_day(id), "upkeep_per_day": self.upkeep_per_day(id),
                       "upgrades": st.upgrades, "heat": st.heat.round(), "vehicles": st.vehicles, "capacity": self.capacity(id),
                       "storage": d.map(|d| d.storage.as_str()).unwrap_or(""), "position": d.and_then(|d| d.position)})
            })
            .collect();
        json!({"owned": owned, "for_sale": self.defs.keys().filter(|k| !self.owned.contains(*k)).collect::<Vec<_>>()})
    }
}

fn raid_inner(props: &mut Properties, inv: &mut Inventory, id: &str, fraction: f64, cause: &str, o: &mut Out) -> Value {
    let fraction = fraction.clamp(0.0, 1.0);
    let storage = props.defs.get(id).map(|d| d.storage.clone()).unwrap_or_default();
    let st = props.state.entry(id.to_string()).or_default();
    let lost = (st.stored as f64 * fraction).round() as i64;
    st.stored -= lost;
    st.raids += 1;
    let mut items = BTreeMap::new();
    if !storage.is_empty() {
        let held: Vec<(String, u32)> = inv.containers.get(&storage).map(|c| c.iter().map(|(k, n)| (k.clone(), *n)).collect()).unwrap_or_default();
        for (item, n) in held {
            let take = (n as f64 * fraction).ceil().min(n as f64) as u32;
            if take > 0 && inv.container_take(&storage, &item, take).is_ok() {
                items.insert(item, take);
            }
        }
    }
    let data = json!({"property": id, "income_lost": lost, "items_lost": items, "cause": cause});
    o.event("property_raided", data.clone());
    o.toast(format!("{} was raided!", props.defs.get(id).map(|d| d.display_name()).unwrap_or(id)));
    data
}

fn get_def(g: &Gameplay, id: &str) -> Result<PropertyDef, String> {
    g.property.defs.get(id).cloned().ok_or_else(|| unknown_id("property", id, g.property.defs.keys()))
}

fn near_check(def: &PropertyDef, remote: bool, view: &WorldView) -> Result<(), String> {
    if remote {
        return Ok(());
    }
    if let Some(p) = def.position {
        let d = dist2d(view.player_pos, p);
        if d > def.radius {
            return Err(format!("too far from {} ({d:.0} m, must be within {} m)", def.display_name(), def.radius));
        }
    }
    Ok(())
}

/// Buy a property with the player's money: checks it is for sale, its condition and (with
/// `buy_on_site`) the distance, then runs its `on_buy` actions.
pub fn buy_property(g: &mut Gameplay, id: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let r = try_buy(g, id, view, out);
    if let Err(e) = &r {
        out.event("property_purchase_failed", json!({"property": id, "reason": e}));
    }
    r
}

fn try_buy(g: &mut Gameplay, id: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let def = get_def(g, id)?;
    if g.property.owns(id) {
        return Err(format!("you already own {}", def.display_name()));
    }
    if !g.enabled(id) {
        return Err(format!("{} is not for sale", def.display_name()));
    }
    if let Some(c) = &def.requires {
        if !c.eval(g, view) {
            return Err(format!("{} is not for sale to you yet", def.display_name()));
        }
    }
    if def.buy_on_site {
        near_check(&def, false, view)?;
    }
    g.economy.add_money(-def.price, &format!("bought property {id}"), out)?;
    g.property.clock = g.economy.game_hours();
    g.property.owned.insert(id.to_string());
    g.property.state.insert(id.to_string(), PropState { settled: g.property.clock, ..Default::default() });
    if !def.storage.is_empty() {
        g.inventory.set_container_capacity(&def.storage, def.storage_kg);
    }
    out.event("property_bought", json!({"property": id, "price": def.price}));
    g.run_actions(&def.on_buy, view, out);
    Ok(json!({"property": id, "price": def.price, "money": g.economy.money}))
}

/// Sell an owned property: pays back `sell_fraction` of its price and upgrades plus the stored
/// income. Items in its storage stay in the container; parked vehicles are listed in the result.
pub fn sell_property(g: &mut Gameplay, id: &str, out: &mut Out) -> Result<Value, String> {
    let def = get_def(g, id)?;
    if !g.property.owns(id) {
        return Err(format!("you do not own {}", def.display_name()));
    }
    let st = g.property.state.get(id).cloned().unwrap_or_default();
    let invested = st.upgrades.iter().filter_map(|u| def.upgrade(u)).fold(def.price, |a, u| a.saturating_add(u.price));
    let refund = (invested as f64 * def.sell_fraction).round() as i64;
    g.economy.add_money(refund.saturating_add(st.stored), &format!("sold property {id}"), out)?;
    g.property.owned.remove(id);
    g.property.state.remove(id);
    out.event("property_sold", json!({"property": id, "refund": refund, "collected": st.stored, "vehicles": st.vehicles}));
    Ok(json!({"property": id, "refund": refund, "collected": st.stored, "vehicles": st.vehicles, "money": g.economy.money}))
}

/// Move a property's stored income into the player's money.
pub fn collect_income(g: &mut Gameplay, id: &str, remote: bool, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let def = get_def(g, id)?;
    if !g.property.owns(id) {
        return Err(format!("you do not own {}", def.display_name()));
    }
    near_check(&def, remote, view)?;
    let amount = g.property.state.get(id).map(|s| s.stored).unwrap_or(0);
    if amount <= 0 {
        return Err(format!("{} has no income to collect", def.display_name()));
    }
    g.economy.add_money(amount, &format!("income from {id}"), out)?;
    if let Some(s) = g.property.state.get_mut(id) {
        s.stored = 0;
    }
    out.event("property_collected", json!({"property": id, "amount": amount}));
    Ok(json!({"property": id, "amount": amount, "money": g.economy.money}))
}

/// Buy an upgrade for an owned property and run its actions.
pub fn buy_upgrade(g: &mut Gameplay, id: &str, upgrade: &str, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let def = get_def(g, id)?;
    if !g.property.owns(id) {
        return Err(format!("you do not own {}", def.display_name()));
    }
    let up = def.upgrade(upgrade).cloned().ok_or_else(|| format!("property '{id}': {}", unknown_id("upgrade", upgrade, def.upgrades.iter().map(|u| &u.id).collect::<Vec<_>>())))?;
    if g.property.state.get(id).is_some_and(|s| s.upgrades.contains(upgrade)) {
        return Err(format!("{} already has '{upgrade}'", def.display_name()));
    }
    if let Some(c) = &up.requires {
        if !c.eval(g, view) {
            return Err(format!("upgrade '{upgrade}' is not available yet"));
        }
    }
    g.economy.add_money(-up.price, &format!("upgrade {id}.{upgrade}"), out)?;
    g.property.state.entry(id.to_string()).or_default().upgrades.insert(upgrade.to_string());
    out.event("property_upgraded", json!({"property": id, "upgrade": upgrade, "price": up.price}));
    g.run_actions(&up.actions, view, out);
    Ok(json!({"property": id, "upgrade": upgrade, "income_per_day": g.property.income_per_day(id), "money": g.economy.money}))
}

/// Raid an owned property: takes `fraction` (default its `raid_loss`) of the stored income and of
/// each item in its storage. Raises `property_raided`.
pub fn raid_property(g: &mut Gameplay, id: &str, fraction: Option<f64>, out: &mut Out) -> Result<Value, String> {
    let def = get_def(g, id)?;
    if !g.property.owns(id) {
        return Err(format!("you do not own {}", def.display_name()));
    }
    let f = fraction.unwrap_or(def.raid_loss);
    if !(0.0..=1.0).contains(&f) {
        return Err("fraction must be between 0 and 1".into());
    }
    let mut props = std::mem::take(&mut g.property);
    let r = raid_inner(&mut props, &mut g.inventory, id, f, "raid", out);
    g.property = props;
    Ok(r)
}

fn owned_storage(g: &Gameplay, id: &str, remote: bool, view: &WorldView) -> Result<String, String> {
    let def = get_def(g, id)?;
    if !g.property.owns(id) {
        return Err(format!("you do not own {}", def.display_name()));
    }
    if def.storage.is_empty() {
        return Err(format!("{} has no storage", def.display_name()));
    }
    near_check(&def, remote, view)?;
    Ok(def.storage)
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "property_state", doc: "Owned properties with stored income, income and upkeep per day, upgrades, heat, parked vehicles and storage; and the ids still for sale.", params: &[], returns: "{owned: [{id, name, kind, stored, income_per_day, upkeep_per_day, upgrades, heat, vehicles, capacity, storage}], for_sale: [id]}" },
        OpSpec { name: "property_list", doc: "Every defined property with its price, kind, owner status and whether the player may buy it now.", params: &[], returns: "[{id, name, kind, price, owned, available, reason, income_per_day, upgrades: [{id, price, bought}]}]" },
        OpSpec { name: "property_buy", doc: "Buy a property with the player's money (checks its condition, and the distance when it must be bought on site). Raises `property_bought` or `property_purchase_failed`.", params: const { &[p("property", "str", true, "Property id")] }, returns: "{property, price, money}" },
        OpSpec { name: "property_sell", doc: "Sell an owned property for its sell_fraction of price and upgrades, plus its stored income.", params: const { &[p("property", "str", true, "Property id")] }, returns: "{property, refund, collected, vehicles, money}" },
        OpSpec { name: "property_collect", doc: "Collect a property's stored income (the player must be there unless remote).", params: const { &[p("property", "str", true, "Property id"), p("remote", "bool", false, "Skip the distance check")] }, returns: "{property, amount, money}" },
        OpSpec { name: "property_upgrade", doc: "Buy an upgrade for an owned property; raises income or capacity and runs the upgrade's actions.", params: const { &[p("property", "str", true, "Property id"), p("upgrade", "str", true, "Upgrade id")] }, returns: "{property, upgrade, income_per_day, money}" },
        OpSpec { name: "property_raid", doc: "Raid an owned property (police or rivals): takes a fraction of its stored income and stored items. Raises `property_raided`.", params: const { &[p("property", "str", true, "Property id"), p("fraction", "num", false, "0..1, default the property's raid_loss")] }, returns: "{property, income_lost, items_lost: {item: n}}" },
        OpSpec { name: "property_heat", doc: "Add (or with a negative amount, remove) heat on an owned property. At its raid_heat it is raided on the next update.", params: const { &[p("property", "str", true, "Property id"), p("amount", "num", true, "Heat to add")] }, returns: "{property, heat, raid_heat}" },
        OpSpec { name: "property_give", doc: "Hand a property to the player for free, or take it away with owned false (no money changes).", params: const { &[p("property", "str", true, "Property id"), p("owned", "bool", false, "Default true")] }, returns: "{property, owned}" },
        OpSpec { name: "property_park", doc: "Park a vehicle in an owned garage (up to its capacity), or take it out with retrieve true.", params: const { &[p("property", "str", true, "Property id"), p("vehicle", "str", true, "Vehicle id or name"), p("retrieve", "bool", false, "Take the vehicle out instead")] }, returns: "{property, vehicles}" },
        OpSpec { name: "property_store", doc: "Move carried items into an owned property's storage, or out of it with retrieve true (the player must be there unless remote).", params: const { &[p("property", "str", true, "Property id"), p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)"), p("retrieve", "bool", false, "Take items out instead"), p("remote", "bool", false, "Skip the distance check")] }, returns: "{property, container, items: {item: n}}" },
        OpSpec { name: "property_define", doc: "Add or replace property definitions (a list of objects with ids, or an object keyed by id). See the property module docs for the fields.", params: const { &[p("properties", "any", true, "Property definitions")] }, returns: "{defined}" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "property_state" => Ok(g.property.summary()),
        "property_list" => {
            let list: Vec<Value> = g
                .property
                .defs
                .values()
                .map(|d| {
                    let reason = if g.property.owns(&d.id) {
                        Some("owned".to_string())
                    } else if !g.enabled(&d.id) {
                        Some("not for sale".to_string())
                    } else if d.requires.as_ref().is_some_and(|c| !c.eval(g, v)) {
                        Some("requirements not met".to_string())
                    } else if g.economy.money.saturating_add(g.economy.config.max_debt) < d.price {
                        Some("not enough money".to_string())
                    } else {
                        None
                    };
                    let st = g.property.state.get(&d.id);
                    let ups: Vec<Value> = d.upgrades.iter().map(|u| json!({"id": u.id, "name": u.name, "price": u.price, "bought": st.is_some_and(|s| s.upgrades.contains(&u.id))})).collect();
                    json!({"id": d.id, "name": d.display_name(), "kind": d.kind, "price": d.price, "owned": g.property.owns(&d.id),
                           "available": reason.is_none(), "reason": reason, "income_per_day": d.income_per_day, "position": d.position, "upgrades": ups})
                })
                .collect();
            Ok(json!(list))
        }
        "property_buy" => buy_property(g, arg_str(p, "property")?, v, o),
        "property_sell" => sell_property(g, arg_str(p, "property")?, o),
        "property_collect" => collect_income(g, arg_str(p, "property")?, arg_bool(p, "remote"), v, o),
        "property_upgrade" => buy_upgrade(g, arg_str(p, "property")?, arg_str(p, "upgrade")?, v, o),
        "property_raid" => raid_property(g, arg_str(p, "property")?, arg_f64(p, "fraction"), o),
        "property_heat" => {
            let id = arg_str(p, "property")?;
            let def = get_def(g, id)?;
            let heat = g.property.add_heat(id, arg_f64(p, "amount").ok_or("'amount' must be a number")?)?;
            Ok(json!({"property": id, "heat": heat, "raid_heat": def.raid_heat}))
        }
        "property_give" => {
            let id = arg_str(p, "property")?;
            let on = p.get("owned").and_then(|x| x.as_bool()).unwrap_or(true);
            g.property.set_owned(id, on, o)?;
            Ok(json!({"property": id, "owned": g.property.owns(id)}))
        }
        "property_park" => {
            let id = arg_str(p, "property")?;
            let veh = arg_str(p, "vehicle")?;
            if arg_bool(p, "retrieve") {
                g.property.unpark(id, veh, o)?;
            } else {
                g.property.park(id, veh, o)?;
            }
            Ok(json!({"property": id, "vehicles": g.property.state.get(id).map(|s| s.vehicles.clone()).unwrap_or_default()}))
        }
        "property_store" => {
            let id = arg_str(p, "property")?;
            let c = owned_storage(g, id, arg_bool(p, "remote"), v)?;
            let item = arg_str(p, "item")?;
            let n = arg_u32(p, "count", 1, 1)?;
            if arg_bool(p, "retrieve") {
                g.inventory.retrieve(&c, item, n, o)?;
            } else {
                g.inventory.store(&c, item, n, o)?;
            }
            Ok(json!({"property": id, "container": c, "items": g.inventory.containers.get(&c).cloned().unwrap_or_default()}))
        }
        "property_define" => {
            let defs = p.get("properties").ok_or("missing parameter 'properties'")?;
            g.property.define(defs)?;
            Ok(json!({"defined": g.property.defs.len()}))
        }
        _ => Err(format!("no property operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Gameplay {
        let mut g = Gameplay::default();
        g.define(&json!({
            "money": 100000,
            "items": [{"id": "coke", "weight": 0.1, "value": 200, "illegal": true}],
            "properties": [
                {"id": "safehouse", "kind": "safehouse", "price": 20000, "position": [300, 0, 0], "radius": 8, "storage": "safehouse.locker", "storage_kg": 5},
                {"id": "carwash", "kind": "business", "price": 50000, "income_per_day": 1000, "upkeep_per_day": 100, "max_stored": 2500,
                 "raid_heat": 100, "heat_decay_per_day": 24, "storage": "carwash.back",
                 "upgrades": [{"id": "wax", "price": 10000, "income_bonus": 500, "actions": [{"do": "set", "var": "waxed", "value": true}]}]},
                {"id": "garage", "kind": "garage", "price": 1000, "capacity": 1, "requires": {"flag": "met_mechanic"}}
            ]
        }))
        .unwrap();
        g
    }

    /// Run the economy clock and the property tick at a game hour.
    fn at_hour(g: &mut Gameplay, h: f64, o: &mut Out) {
        let mut w = WorldView::empty();
        w.day = (h / 24.0).floor();
        w.time_of_day = h - w.day * 24.0;
        g.economy.tick(0.0, &w, o);
        let mut props = std::mem::take(&mut g.property);
        props.tick(0.0, &w, g, o);
        g.property = props;
    }

    #[test]
    fn definitions_parse_and_errors_are_clear() {
        let g = game();
        assert_eq!(g.property.defs.len(), 3);
        assert_eq!(g.property.defs["carwash"].upgrades[0].income_bonus, 500);
        let mut p = Properties::default();
        let e = p.define(&json!([{"id": "x", "incom_per_day": 5}])).unwrap_err();
        assert!(e.contains("property 'x'") && e.contains("incom_per_day"), "{e}");
        assert!(p.define(&json!([{"id": "x", "sell_fraction": 2}])).unwrap_err().contains("between 0 and 1"));
        assert!(p.define(&json!({"x": {"upgrades": [{"id": "a"}, {"id": "a"}]}})).unwrap_err().contains("twice"));
        let mut g = game();
        let mut o = Out::default();
        assert!(g.property.set_owned("carwsh", true, &mut o).unwrap_err().contains("did you mean 'carwash'"));
        // nothing defined: anything goes
        let mut q = Properties::default();
        q.set_owned("anything", true, &mut o).unwrap();
        assert!(q.owns("anything"));
    }

    #[test]
    fn buying_selling_and_requirements() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        buy_property(&mut g, "safehouse", &v, &mut o).unwrap();
        assert!(g.property.owns("safehouse"));
        assert_eq!(g.economy.money, 80000);
        assert!(buy_property(&mut g, "safehouse", &v, &mut o).unwrap_err().contains("already own"));
        assert!(buy_property(&mut g, "garage", &v, &mut o).unwrap_err().contains("not for sale to you"));
        assert!(o.events.iter().any(|e| e.kind == "property_purchase_failed"));
        g.economy.money = 10;
        assert!(buy_property(&mut g, "carwash", &v, &mut o).unwrap_err().contains("not enough money"));
        let r = sell_property(&mut g, "safehouse", &mut o).unwrap();
        assert_eq!(r["refund"], 10000);
        assert_eq!(g.economy.money, 10010);
        assert!(!g.property.owns("safehouse"));
    }

    #[test]
    fn income_accumulates_capped_with_upkeep_and_upgrades() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        at_hour(&mut g, 0.0, &mut o);
        buy_property(&mut g, "carwash", &v, &mut o).unwrap();
        at_hour(&mut g, 23.0, &mut o);
        assert_eq!(g.property.state["carwash"].stored, 0);
        at_hour(&mut g, 24.5, &mut o);
        assert_eq!(g.property.state["carwash"].stored, 1000);
        assert_eq!(g.economy.money, 50000 - 100);
        at_hour(&mut g, 24.0 * 5.0, &mut o);
        assert_eq!(g.property.state["carwash"].stored, 2500); // capped
        let r = collect_income(&mut g, "carwash", true, &v, &mut o).unwrap();
        assert_eq!(r["amount"], 2500);
        assert!(collect_income(&mut g, "carwash", true, &v, &mut o).unwrap_err().contains("no income"));
        buy_upgrade(&mut g, "carwash", "wax", &v, &mut o).unwrap();
        assert!(g.flag("waxed"));
        assert_eq!(g.property.income_per_day("carwash"), 1500);
        assert!(buy_upgrade(&mut g, "carwash", "wax", &v, &mut o).unwrap_err().contains("already has"));
        assert!(buy_upgrade(&mut g, "carwash", "wx", &v, &mut o).unwrap_err().contains("did you mean 'wax'"));
        // upkeep from stored income when broke
        g.economy.money = 0;
        at_hour(&mut g, 24.0 * 6.0, &mut o);
        assert_eq!(g.property.state["carwash"].stored, 1400);
    }

    #[test]
    fn raids_take_income_and_stock_and_heat_triggers_them() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        buy_property(&mut g, "carwash", &v, &mut o).unwrap();
        g.property.state.get_mut("carwash").unwrap().stored = 2000;
        g.inventory.container_put("carwash.back", "coke", 10).unwrap();
        let r = raid_property(&mut g, "carwash", Some(0.5), &mut o).unwrap();
        assert_eq!(r["income_lost"], 1000);
        assert_eq!(r["items_lost"]["coke"], 5);
        assert_eq!(g.inventory.container_count("carwash.back", "coke"), 5);
        // heat
        g.property.add_heat("carwash", 150.0).unwrap();
        at_hour(&mut g, 1.0, &mut o);
        assert_eq!(g.property.state["carwash"].raids, 2);
        assert_eq!(g.property.state["carwash"].heat, 0.0);
        assert!(o.events.iter().filter(|e| e.kind == "property_raided").count() == 2);
        assert!(raid_property(&mut g, "safehouse", None, &mut o).unwrap_err().contains("do not own"));
    }

    #[test]
    fn parking_and_storage() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        g.vars.insert("met_mechanic".into(), json!(true));
        buy_property(&mut g, "garage", &v, &mut o).unwrap();
        g.property.park("garage", "infernus", &mut o).unwrap();
        assert!(g.property.park("garage", "banshee", &mut o).unwrap_err().contains("full"));
        g.property.unpark("garage", "infernus", &mut o).unwrap();
        assert!(g.property.unpark("garage", "infernus", &mut o).is_err());
        buy_property(&mut g, "safehouse", &v, &mut o).unwrap();
        g.inventory.add("coke", 60, &mut o).unwrap();
        // too far, then fine, then over the 5 kg locker limit
        assert!(g.call_op("property_store", &json!({"property": "safehouse", "item": "coke", "count": 10}), &v, &mut o).unwrap_err().contains("too far"));
        let r = g.call_op("property_store", &json!({"property": "safehouse", "item": "coke", "count": 10, "remote": true}), &v, &mut o).unwrap();
        assert_eq!(r["items"]["coke"], 10);
        assert!(g.call_op("property_store", &json!({"property": "safehouse", "item": "coke", "count": 50, "remote": true}), &v, &mut o).unwrap_err().contains("full"));
    }

    #[test]
    fn save_round_trip() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        buy_property(&mut g, "carwash", &v, &mut o).unwrap();
        buy_upgrade(&mut g, "carwash", "wax", &v, &mut o).unwrap();
        let s = serde_json::to_value(&g.property).unwrap();
        let back: Properties = serde_json::from_value(s.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), s);
        assert_eq!(back.income_per_day("carwash"), 1500);
        let old: Properties = serde_json::from_value(json!({"owned": ["x"]})).unwrap();
        assert!(old.owns("x"));
    }

    #[test]
    fn ops_dispatch() {
        let mut g = game();
        let mut o = Out::default();
        let v = WorldView::empty();
        let l = g.call_op("property_list", &json!({}), &v, &mut o).unwrap();
        assert_eq!(l.as_array().unwrap().len(), 3);
        g.call_op("property_buy", &json!({"property": "carwash"}), &v, &mut o).unwrap();
        let h = g.call_op("property_heat", &json!({"property": "carwash", "amount": 10}), &v, &mut o).unwrap();
        assert_eq!(h["heat"], 10.0);
        g.call_op("property_give", &json!({"property": "safehouse"}), &v, &mut o).unwrap();
        let s = g.call_op("property_state", &json!({}), &v, &mut o).unwrap();
        assert_eq!(s["owned"].as_array().unwrap().len(), 2);
        assert_eq!(s["for_sale"][0], "garage");
        // the mission action path
        let acts: Vec<Action> = serde_json::from_value(json!([{"do": "property", "property": "safehouse", "owned": false}])).unwrap();
        g.run_actions(&acts, &v, &mut o);
        assert!(!g.property.owns("safehouse"));
    }
}
