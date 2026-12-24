//! Economy: the player's money, a log of transactions, shops, and timed wages and bills.
//!
//! Shops are defined in the `shops` key of the gameplay definitions (a list of objects with an
//! `id`, or an object keyed by id); the starting money in `money`:
//!
//! ```json
//! {"money": 500,
//!  "shops": [
//!   {"id": "gunstore", "name": "Ammu-Nation", "kind": "weapons", "position": [120, 0, -40], "radius": 6,
//!    "hours": [8, 22], "faction": "dealers", "buy_mult": 1.0, "sell_mult": 0.4,
//!    "stock": [{"item": "pistol", "price": 900, "count": 3, "restock_hours": 24},
//!              {"item": "ammo_9mm", "requires": {"level": 2}},
//!              "medkit"]},
//!   {"id": "fence", "name": "Back Alley Fence", "fence": true, "buy_mult": 1.5, "sell_mult": 0.6,
//!    "hours": [22, 4], "requires": {"flag": "met_fence"}, "stock": []}
//! ]}
//! ```
//!
//! Shop fields (all optional except `id`): `name`, `kind`, `description`, `position` and `radius`
//! (metres: the player must be this close to trade unless the operation passes `remote`),
//! `hours` (`[open, close]` solar hours, wrapping past midnight; missing = always open),
//! `stock` (items the shop sells: an item id, or `{item, price, count, restock_hours, requires}`;
//! `price` replaces the item's value times `buy_mult`, `count` missing = unlimited, the stock
//! refills to `count` `restock_hours` game hours after the first sale, 0 = never),
//! `buy_mult` (the player pays item value x this, default 1), `sell_mult` (the shop pays item value
//! x this, default 0.5), `buys` (item ids, categories or tags the shop buys; missing = anything
//! with a value, `[]` = nothing), `requires` (a condition gating the whole shop), `faction` (prices
//! follow the player's standing with that faction), `fence` (buys illegal items; honest shops
//! refuse them). A shop switched off with `{"do": "enable", "id": "gunstore", "on": false}` is closed.
//!
//! Faction prices: the price multiplier is `1 - standing x faction_per_point`, kept between
//! `faction_min_mult` and `faction_max_mult` (defaults 0.01, 0.5 and 1.5: -1% per point of
//! standing, at most half price, at worst +50%). A shop can override all three. What the shop pays
//! is divided by the same multiplier, and never more than the shop's own selling price.
//!
//! Settings (`economy_configure`, or `{"shops": {"config": {...}, "list": [...]}}`): `max_debt`
//! (how far money may go below 0, default 0), the faction price settings above, and `wages` /
//! `bills`: `[{"id": "rent", "amount": 200, "every_hours": 168}]`, paid or charged every
//! `every_hours` game hours (default 24). An unpaid bill raises `bill_unpaid`.
//!
//! Game time: the economy keeps its own monotonic clock of game hours (`game_hours`), advanced from
//! the world's `day * 24 + time_of_day`. When the time of day wraps past midnight without the day
//! counter moving it still counts forward; setting the clock back counts as waiting until that time
//! the next day. Restocks, wages, bills and property income (see `property`) all run on this clock.
//!
//! Events: `money_changed`, `item_bought`, `item_sold`, `purchase_failed`, `sale_failed`,
//! `shop_restocked`, `wage_paid`, `bill_paid`, `bill_unpaid`.

use super::inventory::{arg_bool, arg_i64, arg_opt_str, arg_str, arg_u32, def_list, unknown_id};
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Transactions kept in the log.
pub const MAX_LOG: usize = 100;
/// The longest time jump the clock accepts at once (a long sleep or skip), in game hours.
const MAX_CLOCK_JUMP: f64 = 24.0 * 30.0;

/// One item a shop sells.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StockItem {
    pub item: String,
    /// Fixed price (before faction pricing) instead of value x buy_mult.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<i64>,
    /// How many the shop has when full (missing = unlimited).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// Game hours after the first sale until the stock refills (0 = never).
    pub restock_hours: f64,
    /// Only for sale while this holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shop {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    pub radius: f64,
    /// [open, close] solar hours (wraps past midnight).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<[f64; 2]>,
    pub stock: Vec<StockItem>,
    pub buy_mult: f64,
    pub sell_mult: f64,
    /// Item ids, categories or tags the shop buys (missing = anything with a value).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Cond>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faction_per_point: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faction_min_mult: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faction_max_mult: Option<f64>,
    pub fence: bool,
}

impl Default for Shop {
    fn default() -> Self {
        Shop {
            id: String::new(),
            name: String::new(),
            kind: String::new(),
            description: String::new(),
            position: None,
            radius: 6.0,
            hours: None,
            stock: vec![],
            buy_mult: 1.0,
            sell_mult: 0.5,
            buys: None,
            requires: None,
            faction: None,
            faction_per_point: None,
            faction_min_mult: None,
            faction_max_mult: None,
            fence: false,
        }
    }
}

impl Shop {
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() { &self.id } else { &self.name }
    }
    /// Open at this solar hour?
    pub fn open_at(&self, hour: f64) -> bool {
        match self.hours {
            None => true,
            Some([a, b]) => {
                let t = hour.rem_euclid(24.0);
                if (a - b).abs() < 1e-9 {
                    true
                } else if a < b {
                    t >= a && t < b
                } else {
                    t >= a || t < b
                }
            }
        }
    }
    pub fn stock_item(&self, item: &str) -> Option<&StockItem> {
        self.stock.iter().find(|s| s.item == item)
    }
}

/// A recurring payment: wages paid to the player or bills charged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recurring {
    pub id: String,
    pub name: String,
    /// Money per payment (positive; wages add it, bills take it).
    pub amount: i64,
    pub every_hours: f64,
}

impl Default for Recurring {
    fn default() -> Self {
        Recurring { id: String::new(), name: String::new(), amount: 0, every_hours: 24.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyConfig {
    /// How far money may go below 0.
    pub max_debt: i64,
    pub faction_per_point: f64,
    pub faction_min_mult: f64,
    pub faction_max_mult: f64,
    pub wages: Vec<Recurring>,
    pub bills: Vec<Recurring>,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        EconomyConfig { max_debt: 0, faction_per_point: 0.01, faction_min_mult: 0.5, faction_max_mult: 1.5, wages: vec![], bills: vec![] }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transaction {
    /// Game hours (see `game_hours`).
    pub hour: f64,
    pub amount: i64,
    pub balance: i64,
    pub reason: String,
}

/// A shop's current stock of one item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockState {
    pub count: u32,
    /// Game hour when it refills (0 = no refill pending).
    pub restock_at: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Economy {
    pub money: i64,
    pub shops: BTreeMap<String, Shop>,
    pub config: EconomyConfig,
    /// Last transactions, oldest first (at most [`MAX_LOG`]).
    pub log: Vec<Transaction>,
    /// Current stock: shop id -> item id -> state (missing = full).
    pub stock: BTreeMap<String, BTreeMap<String, StockState>>,
    /// Monotonic game-time clock in hours.
    pub game_hours: f64,
    /// The world's `day * 24 + time_of_day` at the last tick.
    pub last_clock: Option<f64>,
    /// When each wage or bill is next due ("wage.id" / "bill.id" -> game hour).
    pub next_due: BTreeMap<String, f64>,
    /// The `money` the game's definitions gave the player to start with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_money: Option<i64>,
    #[serde(skip)]
    last_quarter: Option<i64>,
}

fn check_mult(what: &str, x: f64) -> Result<(), String> {
    if x.is_finite() && x >= 0.0 { Ok(()) } else { Err(format!("{what} must be a number, 0 or more")) }
}

impl Economy {
    /// Add or replace shops (a list of objects with `id`, an object keyed by id, or
    /// `{"config": {...}, "list": [...]}`). Item ids are checked against the item definitions by
    /// [`Economy::check`] and when trading.
    pub fn define_shops(&mut self, v: &Value) -> Result<(), String> {
        if let Some(o) = v.as_object() {
            if o.contains_key("list") && o.keys().all(|k| k == "list" || k == "config") {
                if let Some(c) = o.get("config") {
                    self.configure(c)?;
                }
                return self.define_shops(&o["list"]);
            }
        }
        let mut parsed = vec![];
        for mut d in def_list(v, "shop")? {
            let id = d["id"].as_str().unwrap_or_default().to_string();
            // stock entries may be plain item ids
            if let Some(stock) = d.get_mut("stock").and_then(|s| s.as_array_mut()) {
                for s in stock.iter_mut() {
                    if let Value::String(item) = s {
                        *s = json!({"item": item.clone()});
                    }
                }
            }
            let shop: Shop = serde_json::from_value(d).map_err(|e| format!("shop '{id}': {e}"))?;
            if !(shop.radius.is_finite() && shop.radius > 0.0) {
                return Err(format!("shop '{id}': radius must be more than 0 metres"));
            }
            check_mult(&format!("shop '{id}' buy_mult"), shop.buy_mult)?;
            check_mult(&format!("shop '{id}' sell_mult"), shop.sell_mult)?;
            if let Some([a, b]) = shop.hours {
                if !(0.0..=24.0).contains(&a) || !(0.0..=24.0).contains(&b) {
                    return Err(format!("shop '{id}': hours must be [open, close] between 0 and 24, e.g. [8, 22] or [22, 4]"));
                }
            }
            if let Some(f) = &shop.faction {
                check_id(&format!("shop '{id}' faction"), f)?;
            }
            let mut seen = std::collections::BTreeSet::new();
            for s in &shop.stock {
                check_id(&format!("shop '{id}' stock item"), &s.item)?;
                if !seen.insert(s.item.as_str()) {
                    return Err(format!("shop '{id}': item '{}' is in the stock twice", s.item));
                }
                if s.price.is_some_and(|p| p < 0) {
                    return Err(format!("shop '{id}' item '{}': price must be 0 or more", s.item));
                }
                if !(s.restock_hours.is_finite() && s.restock_hours >= 0.0) {
                    return Err(format!("shop '{id}' item '{}': restock_hours must be 0 or more", s.item));
                }
            }
            parsed.push(shop);
        }
        for s in parsed {
            // stock of items no longer sold is forgotten
            if let Some(st) = self.stock.get_mut(&s.id) {
                st.retain(|k, _| s.stock_item(k).is_some());
            }
            self.shops.insert(s.id.clone(), s);
        }
        Ok(())
    }

    /// Change settings (keys optional): `max_debt`, `faction_per_point`, `faction_min_mult`,
    /// `faction_max_mult`, `wages`, `bills`.
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let o = v.as_object().ok_or("economy settings must be an object")?;
        let mut cur = serde_json::to_value(&self.config).map_err(|e| e.to_string())?;
        for (k, val) in o {
            if !["max_debt", "faction_per_point", "faction_min_mult", "faction_max_mult", "wages", "bills"].contains(&k.as_str()) {
                return Err(format!("unknown economy setting '{k}' (known: max_debt, faction_per_point, faction_min_mult, faction_max_mult, wages, bills)"));
            }
            cur[k] = val.clone();
        }
        let c: EconomyConfig = serde_json::from_value(cur).map_err(|e| format!("economy settings: {e}"))?;
        if c.max_debt < 0 {
            return Err("max_debt must be 0 or more".into());
        }
        check_mult("faction_min_mult", c.faction_min_mult)?;
        check_mult("faction_max_mult", c.faction_max_mult)?;
        if !c.faction_per_point.is_finite() {
            return Err("faction_per_point must be a number".into());
        }
        for (kind, list) in [("wage", &c.wages), ("bill", &c.bills)] {
            for r in list {
                check_id(kind, &r.id)?;
                if r.amount < 0 {
                    return Err(format!("{kind} '{}': amount must be 0 or more (wages add it, bills take it)", r.id));
                }
                if !(r.every_hours.is_finite() && r.every_hours >= 0.1) {
                    return Err(format!("{kind} '{}': every_hours must be at least 0.1", r.id));
                }
            }
        }
        self.next_due.retain(|k, _| c.wages.iter().any(|r| *k == format!("wage.{}", r.id)) || c.bills.iter().any(|r| *k == format!("bill.{}", r.id)));
        for (kind, list) in [("wage", &c.wages), ("bill", &c.bills)] {
            for r in list {
                self.next_due.entry(format!("{kind}.{}", r.id)).or_insert(self.game_hours + r.every_hours);
            }
        }
        self.config = c;
        Ok(())
    }

    /// Problems with the shops that need the item definitions (unknown items, items with no price).
    pub fn check(&self, inv: &inventory::Inventory) -> Vec<String> {
        let mut w = vec![];
        for s in self.shops.values() {
            for st in &s.stock {
                if !inv.defs.is_empty() && !inv.defs.contains_key(&st.item) {
                    w.push(format!("shop '{}' item '{}': {}", s.id, st.item, unknown_id("item", &st.item, inv.defs.keys())));
                } else if st.price.is_none() && inv.defs.get(&st.item).is_none_or(|d| d.value == 0) {
                    w.push(format!("shop '{}' item '{}': no price and the item has no value, so it is free", s.id, st.item));
                }
            }
        }
        w
    }

    /// The starting money of the game's definitions. Loading the same definitions again (a hot
    /// reload while playing) leaves the player's money alone; a changed amount is applied.
    pub fn set_start_money(&mut self, a: i64) -> Result<(), String> {
        if a < -self.config.max_debt {
            return Err(format!("money must be {} or more", -self.config.max_debt));
        }
        if self.start_money != Some(a) {
            self.start_money = Some(a);
            self.money = a;
        }
        Ok(())
    }

    /// Give (positive) or take (negative) money. Fails, changing nothing, if money would go below
    /// the allowed debt.
    pub fn add_money(&mut self, a: i64, r: &str, o: &mut Out) -> Result<(), String> {
        if a == 0 {
            return Ok(());
        }
        let new = self.money.saturating_add(a);
        if a < 0 && new < -self.config.max_debt {
            return Err(if self.config.max_debt > 0 {
                format!("not enough money: have ${}, need ${} (debt limit ${})", self.money, a.unsigned_abs(), self.config.max_debt)
            } else {
                format!("not enough money: have ${}, need ${}", self.money, a.unsigned_abs())
            });
        }
        self.money = new;
        self.log.push(Transaction { hour: self.game_hours, amount: a, balance: new, reason: r.to_string() });
        if self.log.len() > MAX_LOG {
            let extra = self.log.len() - MAX_LOG;
            self.log.drain(..extra);
        }
        o.event("money_changed", json!({"amount": a, "money": new, "reason": r}));
        Ok(())
    }

    /// Game hours on the economy's clock (restocks, wages, property income use it).
    pub fn game_hours(&self) -> f64 {
        self.game_hours
    }

    /// Advance the clock; every 15 game minutes refill shops and pay wages and bills.
    pub fn tick(&mut self, _dt: f64, v: &WorldView, o: &mut Out) {
        let now = v.day * 24.0 + v.time_of_day;
        if !now.is_finite() {
            return;
        }
        if let Some(last) = self.last_clock {
            let mut d = now - last;
            if d < 0.0 {
                d = if d >= -24.0 { d + 24.0 } else { 0.0 };
            }
            if d > MAX_CLOCK_JUMP {
                d = 0.0;
            }
            self.game_hours += d;
        }
        self.last_clock = Some(now);
        let q = (self.game_hours * 4.0).floor() as i64;
        if self.last_quarter == Some(q) {
            return;
        }
        self.last_quarter = Some(q);
        self.restock_due(o);
        self.pay_recurring(o);
    }

    fn restock_due(&mut self, o: &mut Out) {
        let h = self.game_hours;
        for (shop_id, items) in self.stock.iter_mut() {
            let Some(shop) = self.shops.get(shop_id) else { continue };
            for (item, st) in items.iter_mut() {
                if st.restock_at > 0.0 && h >= st.restock_at {
                    st.restock_at = 0.0;
                    if let Some(full) = shop.stock_item(item).and_then(|s| s.count) {
                        st.count = st.count.max(full);
                        o.event("shop_restocked", json!({"shop": shop_id, "item": item, "count": st.count}));
                    }
                }
            }
        }
    }

    fn pay_recurring(&mut self, o: &mut Out) {
        let h = self.game_hours;
        let list: Vec<(bool, Recurring)> = self.config.wages.iter().map(|r| (true, r.clone())).chain(self.config.bills.iter().map(|r| (false, r.clone()))).collect();
        for (wage, r) in list {
            let key = format!("{}.{}", if wage { "wage" } else { "bill" }, r.id);
            let due = *self.next_due.entry(key.clone()).or_insert(h + r.every_hours);
            if h < due {
                continue;
            }
            // pay each period missed, but at most 30 at once
            let periods = (((h - due) / r.every_hours).floor() as i64 + 1).clamp(1, 30);
            self.next_due.insert(key, due + periods as f64 * r.every_hours);
            let amount = r.amount.saturating_mul(periods);
            let name = if r.name.is_empty() { r.id.clone() } else { r.name.clone() };
            if wage {
                let _ = self.add_money(amount, &format!("wage: {name}"), o);
                o.event("wage_paid", json!({"id": r.id, "amount": amount}));
            } else {
                match self.add_money(-amount, &format!("bill: {name}"), o) {
                    Ok(()) => o.event("bill_paid", json!({"id": r.id, "amount": amount})),
                    Err(e) => {
                        o.event("bill_unpaid", json!({"id": r.id, "amount": amount, "money": self.money}));
                        o.toast(format!("Could not pay {name}: {e}"));
                    }
                }
            }
        }
    }

    /// How many of an item a shop has now (None = unlimited).
    pub fn in_stock(&self, shop: &str, item: &str) -> Option<u32> {
        let full = self.shops.get(shop)?.stock_item(item)?.count?;
        Some(self.stock.get(shop).and_then(|s| s.get(item)).map(|s| s.count).unwrap_or(full))
    }

    /// Refill a shop's stock now (all shops when `shop` is None).
    pub fn restock_now(&mut self, shop: Option<&str>) {
        match shop {
            Some(s) => {
                self.stock.remove(s);
            }
            None => self.stock.clear(),
        }
    }

    pub fn summary(&self) -> Value {
        let recent: Vec<&Transaction> = self.log.iter().rev().take(10).collect();
        json!({"money": self.money, "max_debt": self.config.max_debt, "game_hours": (self.game_hours * 100.0).round() / 100.0, "recent": recent})
    }
}

/// The faction price multiplier for a shop (1 when it has no faction).
pub fn faction_mult(g: &Gameplay, shop: &Shop) -> f64 {
    let Some(f) = &shop.faction else { return 1.0 };
    let c = &g.economy.config;
    let per = shop.faction_per_point.unwrap_or(c.faction_per_point);
    let lo = shop.faction_min_mult.unwrap_or(c.faction_min_mult);
    let hi = shop.faction_max_mult.unwrap_or(c.faction_max_mult).max(lo);
    (1.0 - g.reputation.faction_standing(f) * per).clamp(lo, hi)
}

fn base_value(g: &Gameplay, item: &str) -> Option<i64> {
    g.inventory.defs.get(item).map(|d| d.value)
}

/// What the player pays for one of a stocked item at this shop now.
pub fn buy_price(g: &Gameplay, shop: &Shop, st: &StockItem) -> Result<i64, String> {
    let fm = faction_mult(g, shop);
    let base = match st.price {
        Some(p) => p as f64,
        None => match base_value(g, &st.item) {
            Some(v) => v as f64 * shop.buy_mult,
            None => return Err(format!("shop '{}' item '{}': no price and no item definition to take a value from", shop.id, st.item)),
        },
    };
    Ok((base * fm).round().max(0.0) as i64)
}

/// What this shop pays for one of an item now (None = it does not buy it).
pub fn sell_price(g: &Gameplay, shop: &Shop, item: &str) -> Result<i64, String> {
    let def = g.inventory.defs.get(item);
    if def.is_some_and(|d| d.illegal) && !shop.fence {
        return Err(format!("{} does not buy illegal goods like '{item}' (find a fence)", shop.display_name()));
    }
    if let Some(buys) = &shop.buys {
        let ok = buys.iter().any(|b| b == item || def.is_some_and(|d| d.category == *b || d.has_tag(b)));
        if !ok {
            return Err(format!("{} does not buy '{item}' (it buys: {})", shop.display_name(), if buys.is_empty() { "nothing".into() } else { buys.join(", ") }));
        }
    }
    let value = base_value(g, item).unwrap_or(0);
    if value <= 0 {
        return Err(format!("'{item}' is worth nothing to {}", shop.display_name()));
    }
    let fm = faction_mult(g, shop).max(0.01);
    let mut p = (value as f64 * shop.sell_mult / fm).floor().max(0.0) as i64;
    if let Some(st) = shop.stock_item(item) {
        if let Ok(b) = buy_price(g, shop, st) {
            p = p.min(b);
        }
    }
    Ok(p)
}

/// Why the player cannot trade at this shop right now, if they cannot.
fn shop_gate(g: &Gameplay, shop: &Shop, remote: bool, view: &WorldView) -> Result<(), String> {
    if !g.enabled(&shop.id) {
        return Err(format!("{} is closed for good", shop.display_name()));
    }
    if let Some(c) = &shop.requires {
        if !c.eval(g, view) {
            return Err(format!("{} will not trade with you yet", shop.display_name()));
        }
    }
    if !shop.open_at(view.time_of_day) {
        let [a, b] = shop.hours.unwrap_or([0.0, 0.0]);
        return Err(format!("{} is closed (open {a:02}:00-{b:02}:00)", shop.display_name()));
    }
    if !remote {
        if let Some(pos) = shop.position {
            let d = dist2d(view.player_pos, pos);
            if d > shop.radius {
                return Err(format!("too far from {} ({d:.0} m, must be within {} m)", shop.display_name(), shop.radius));
            }
        }
    }
    Ok(())
}

fn get_shop(g: &Gameplay, shop: &str) -> Result<Shop, String> {
    g.economy.shops.get(shop).cloned().ok_or_else(|| unknown_id("shop", shop, g.economy.shops.keys()))
}

/// Buy items at a shop: the player must be near it (see [`buy_with`] for remote purchases).
pub fn buy(g: &mut Gameplay, shop: &str, item: &str, count: u32, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    buy_with(g, shop, item, count, false, view, out)
}

/// Buy items at a shop; `remote` skips the distance check (phone or web orders).
pub fn buy_with(g: &mut Gameplay, shop: &str, item: &str, count: u32, remote: bool, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let r = try_buy(g, shop, item, count, remote, view, out);
    if let Err(e) = &r {
        out.event("purchase_failed", json!({"shop": shop, "item": item, "count": count, "reason": e}));
    }
    r
}

fn try_buy(g: &mut Gameplay, shop_id: &str, item: &str, count: u32, remote: bool, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let shop = get_shop(g, shop_id)?;
    if count == 0 {
        return Err("count must be at least 1".into());
    }
    shop_gate(g, &shop, remote, view)?;
    let st = match shop.stock_item(item) {
        Some(s) => s.clone(),
        None => return Err(format!("{} does not sell '{item}'; {}", shop.display_name(), unknown_id("item", item, shop.stock.iter().map(|s| &s.item).collect::<Vec<_>>()))),
    };
    if let Some(c) = &st.requires {
        if !c.eval(g, view) {
            return Err(format!("{} will not sell you '{item}' yet", shop.display_name()));
        }
    }
    if let Some(have) = g.economy.in_stock(shop_id, item) {
        if have < count {
            return Err(format!("{} has only {have} '{item}' in stock", shop.display_name()));
        }
    }
    let unit = buy_price(g, &shop, &st)?;
    let total = unit.saturating_mul(count as i64);
    // the item must be known (when items are defined) and fit
    if !g.inventory.defs.is_empty() && !g.inventory.defs.contains_key(item) {
        return Err(format!("shop '{shop_id}' item '{item}': {}", unknown_id("item", item, g.inventory.defs.keys())));
    }
    let room = g.inventory.room_for(item);
    if room < count {
        out.event("inventory_full", json!({"item": item, "wanted": count, "added": 0}));
        return Err(format!("no room to carry {count} '{item}' (room for {room})"));
    }
    g.economy.add_money(-total, &format!("bought {count} {item} at {shop_id}"), out)?;
    g.inventory.add(item, count, out)?;
    if let Some(have) = g.economy.in_stock(shop_id, item) {
        let restock = if st.restock_hours > 0.0 { g.economy.game_hours + st.restock_hours } else { 0.0 };
        let e = g.economy.stock.entry(shop_id.to_string()).or_default().entry(item.to_string()).or_default();
        e.count = have - count;
        if e.restock_at <= 0.0 {
            e.restock_at = restock;
        }
    }
    out.event("item_bought", json!({"shop": shop_id, "item": item, "count": count, "price": unit, "total": total}));
    Ok(json!({"shop": shop_id, "item": item, "count": count, "price": unit, "total": total, "money": g.economy.money}))
}

/// Sell carried items to a shop: the player must be near it (see [`sell_with`]).
pub fn sell(g: &mut Gameplay, shop: &str, item: &str, count: u32, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    sell_with(g, shop, item, count, false, view, out)
}

pub fn sell_with(g: &mut Gameplay, shop: &str, item: &str, count: u32, remote: bool, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let r = try_sell(g, shop, item, count, remote, view, out);
    if let Err(e) = &r {
        out.event("sale_failed", json!({"shop": shop, "item": item, "count": count, "reason": e}));
    }
    r
}

fn try_sell(g: &mut Gameplay, shop_id: &str, item: &str, count: u32, remote: bool, view: &WorldView, out: &mut Out) -> Result<Value, String> {
    let shop = get_shop(g, shop_id)?;
    if count == 0 {
        return Err("count must be at least 1".into());
    }
    shop_gate(g, &shop, remote, view)?;
    let have = g.inventory.count(item);
    if have < count {
        return Err(format!("you carry {have} '{item}', not {count}"));
    }
    let unit = sell_price(g, &shop, item)?;
    let total = unit.saturating_mul(count as i64);
    g.inventory.remove(item, count, out)?;
    g.economy.add_money(total, &format!("sold {count} {item} at {shop_id}"), out)?;
    if let Some(cur) = g.economy.in_stock(shop_id, item) {
        let e = g.economy.stock.entry(shop_id.to_string()).or_default().entry(item.to_string()).or_default();
        e.count = cur.saturating_add(count);
    }
    out.event("item_sold", json!({"shop": shop_id, "item": item, "count": count, "price": unit, "total": total}));
    Ok(json!({"shop": shop_id, "item": item, "count": count, "price": unit, "total": total, "money": g.economy.money}))
}

/// A shop as the player sees it now: open or not, what it sells and for how much, and what it
/// would pay for each carried item.
pub fn shop_view(g: &Gameplay, shop_id: &str, view: &WorldView) -> Result<Value, String> {
    let shop = get_shop(g, shop_id)?;
    let gate = shop_gate(g, &shop, true, view).err();
    let near = shop.position.is_none_or(|p| dist2d(view.player_pos, p) <= shop.radius);
    let items: Vec<Value> = shop
        .stock
        .iter()
        .map(|st| {
            let locked = st.requires.as_ref().is_some_and(|c| !c.eval(g, view));
            let name = g.inventory.defs.get(&st.item).map(|d| d.display_name().to_string()).unwrap_or(st.item.clone());
            json!({"item": st.item, "name": name, "price": buy_price(g, &shop, st).ok(), "stock": g.economy.in_stock(shop_id, &st.item),
                   "available": !locked && g.economy.in_stock(shop_id, &st.item) != Some(0), "locked": locked})
        })
        .collect();
    let offers: Vec<Value> = g.inventory.items.iter().filter_map(|(k, n)| sell_price(g, &shop, k).ok().map(|p| json!({"item": k, "count": n, "price": p}))).collect();
    Ok(json!({"id": shop.id, "name": shop.display_name(), "kind": shop.kind, "open": gate.is_none(), "closed_reason": gate, "near": near,
              "price_mult": faction_mult(g, &shop), "fence": shop.fence, "items": items, "buys_from_you": offers, "money": g.economy.money}))
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec { name: "economy_state", doc: "The player's money, the debt limit, the game-hour clock and the last transactions.", params: const { &[p("log", "int", false, "How many recent transactions (default 10, at most 100)")] }, returns: "{money, max_debt, game_hours, recent: [{hour, amount, balance, reason}]}" },
        OpSpec { name: "money_add", doc: "Give (positive) or take (negative) money. Fails if the player cannot pay (beyond the debt limit).", params: const { &[p("amount", "int", true, "Money to add or take"), p("reason", "str", false, "Shown in the transaction log")] }, returns: "{money}" },
        OpSpec { name: "shop_list", doc: "Every shop with whether it is open now, its distance from the player and whether the player is close enough to trade.", params: &[], returns: "[{id, name, kind, open, distance, near, fence}]" },
        OpSpec { name: "shop_view", doc: "One shop as the player sees it: open or closed and why, the items for sale with prices and stock, and what it would pay for each carried item.", params: const { &[p("shop", "str", true, "Shop id")] }, returns: "{id, name, open, closed_reason, near, price_mult, items: [{item, price, stock, available, locked}], buys_from_you: [{item, count, price}], money}" },
        OpSpec { name: "shop_buy", doc: "Buy items at a shop: checks opening hours, distance, conditions, stock, carry room and money, then moves money and items. Raises `item_bought`, or `purchase_failed` with the reason.", params: const { &[p("shop", "str", true, "Shop id"), p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)"), p("remote", "bool", false, "Skip the distance check (phone or web order)")] }, returns: "{shop, item, count, price, total, money}" },
        OpSpec { name: "shop_sell", doc: "Sell carried items to a shop at its buying price. Honest shops refuse illegal items; fences take them. Raises `item_sold`, or `sale_failed` with the reason.", params: const { &[p("shop", "str", true, "Shop id"), p("item", "str", true, "Item id"), p("count", "int", false, "How many (default 1)"), p("remote", "bool", false, "Skip the distance check")] }, returns: "{shop, item, count, price, total, money}" },
        OpSpec { name: "shop_restock", doc: "Refill a shop's stock now, or every shop's when no shop is given.", params: const { &[p("shop", "str", false, "Shop id")] }, returns: "{restocked}" },
        OpSpec { name: "shop_define", doc: "Add or replace shops (a list of objects with ids, or an object keyed by id). Returns warnings about unknown items.", params: const { &[p("shops", "any", true, "Shop definitions (see the economy module docs)")] }, returns: "{defined, warnings: [..]}" },
        OpSpec { name: "economy_configure", doc: "Change economy settings: debt limit, faction pricing, and recurring wages and bills ([{id, amount, every_hours}]).", params: const { &[p("max_debt", "int", false, "How far money may go below 0"), p("faction_per_point", "num", false, "Price change per point of faction standing (0.01 = 1%)"), p("faction_min_mult", "num", false, "Lowest price multiplier"), p("faction_max_mult", "num", false, "Highest price multiplier"), p("wages", "arr", false, "Recurring income"), p("bills", "arr", false, "Recurring expenses")] }, returns: "the settings" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, p: &Value, v: &WorldView, o: &mut Out) -> Result<Value, String> {
    match op {
        "economy_state" => {
            let n = arg_u32(p, "log", 10, 0)?.min(MAX_LOG as u32) as usize;
            let recent: Vec<&Transaction> = g.economy.log.iter().rev().take(n).collect();
            Ok(json!({"money": g.economy.money, "max_debt": g.economy.config.max_debt, "game_hours": g.economy.game_hours, "recent": recent}))
        }
        "money_add" => {
            let a = arg_i64(p, "amount")?;
            g.economy.add_money(a, arg_opt_str(p, "reason").unwrap_or("agent"), o)?;
            Ok(json!({"money": g.economy.money}))
        }
        "shop_list" => {
            let list: Vec<Value> = g
                .economy
                .shops
                .values()
                .map(|s| {
                    let d = s.position.map(|pos| dist2d(v.player_pos, pos));
                    json!({"id": s.id, "name": s.display_name(), "kind": s.kind, "open": shop_gate(g, s, true, v).is_ok(),
                           "distance": d.map(|d| d.round()), "near": d.is_none_or(|d| d <= s.radius), "fence": s.fence})
                })
                .collect();
            Ok(json!(list))
        }
        "shop_view" => shop_view(g, arg_str(p, "shop")?, v),
        "shop_buy" | "shop_sell" => {
            let shop = arg_str(p, "shop")?;
            let item = arg_str(p, "item")?;
            let n = arg_u32(p, "count", 1, 1)?;
            let remote = arg_bool(p, "remote");
            if op == "shop_buy" { buy_with(g, shop, item, n, remote, v, o) } else { sell_with(g, shop, item, n, remote, v, o) }
        }
        "shop_restock" => {
            let s = arg_opt_str(p, "shop");
            if let Some(s) = s {
                get_shop(g, s)?;
            }
            g.economy.restock_now(s);
            Ok(json!({"restocked": s.map(|s| vec![s.to_string()]).unwrap_or_else(|| g.economy.shops.keys().cloned().collect())}))
        }
        "shop_define" => {
            let shops = p.get("shops").ok_or("missing parameter 'shops'")?;
            g.economy.define_shops(shops)?;
            Ok(json!({"defined": g.economy.shops.len(), "warnings": g.economy.check(&g.inventory)}))
        }
        "economy_configure" => {
            let mut cfg = serde_json::Map::new();
            for k in ["max_debt", "faction_per_point", "faction_min_mult", "faction_max_mult", "wages", "bills"] {
                if let Some(x) = p.get(k).filter(|x| !x.is_null()) {
                    cfg.insert(k.into(), x.clone());
                }
            }
            g.economy.configure(&Value::Object(cfg))?;
            Ok(serde_json::to_value(&g.economy.config).unwrap_or_default())
        }
        _ => Err(format!("no economy operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Gameplay {
        let mut g = Gameplay::default();
        g.define(&json!({
            "money": 1000,
            "items": [
                {"id": "pistol", "category": "weapon", "weight": 1.2, "value": 500},
                {"id": "medkit", "category": "consumable", "weight": 0.5, "value": 60},
                {"id": "coke", "category": "drug", "weight": 0.1, "value": 200, "illegal": true},
                {"id": "ring", "category": "valuable", "weight": 0.01, "value": 300}
            ],
            "shops": [
                {"id": "gunstore", "name": "Gun Store", "position": [100, 0, 0], "radius": 6, "hours": [8, 22], "faction": "dealers",
                 "stock": [{"item": "pistol", "count": 2, "restock_hours": 24}, "medkit", {"item": "ring", "price": 1, "requires": {"level": 5}}]},
                {"id": "fence", "fence": true, "sell_mult": 0.6, "hours": [22, 4], "stock": []}
            ]
        }))
        .unwrap();
        g
    }

    fn at(x: f64, hour: f64) -> WorldView<'static> {
        let mut w = WorldView::empty();
        w.player_pos = [x, 0.0, 0.0];
        w.time_of_day = hour;
        w
    }

    #[test]
    fn shops_parse_and_errors_are_clear() {
        let g = game();
        assert_eq!(g.economy.shops["gunstore"].stock.len(), 3);
        assert_eq!(g.economy.shops["gunstore"].stock[1].item, "medkit");
        let mut e = Economy::default();
        let err = e.define_shops(&json!([{"id": "x", "stok": []}])).unwrap_err();
        assert!(err.contains("shop 'x'") && err.contains("stok"), "{err}");
        assert!(e.define_shops(&json!([{"id": "x", "hours": [8, 30]}])).unwrap_err().contains("hours"));
        assert!(e.define_shops(&json!([{"id": "x", "stock": ["a", "a"]}])).unwrap_err().contains("twice"));
        e.define_shops(&json!({"s": {"stock": ["pistl"]}})).unwrap();
        let w = e.check(&g.inventory);
        assert!(w[0].contains("shop 's' item 'pistl'") && w[0].contains("did you mean 'pistol'"), "{w:?}");
    }

    #[test]
    fn buying_checks_everything_and_moves_money_and_items() {
        let mut g = game();
        let mut o = Out::default();
        // too far, then closed, then fine
        assert!(buy(&mut g, "gunstore", "pistol", 1, &at(0.0, 12.0), &mut o).unwrap_err().contains("too far"));
        assert!(buy(&mut g, "gunstore", "pistol", 1, &at(100.0, 23.0), &mut o).unwrap_err().contains("closed"));
        assert!(o.events.iter().any(|e| e.kind == "purchase_failed"));
        let r = buy(&mut g, "gunstore", "pistol", 1, &at(100.0, 12.0), &mut o).unwrap();
        assert_eq!(r["total"], 500);
        assert_eq!(g.economy.money, 500);
        assert_eq!(g.inventory.count("pistol"), 1);
        assert_eq!(g.economy.in_stock("gunstore", "pistol"), Some(1));
        // not enough money, gated item, unknown item, remote
        assert!(buy(&mut g, "gunstore", "pistol", 1, &at(100.0, 12.0), &mut o).is_ok());
        assert!(buy(&mut g, "gunstore", "pistol", 1, &at(100.0, 12.0), &mut o).unwrap_err().contains("only 0"));
        assert!(buy(&mut g, "gunstore", "ring", 1, &at(100.0, 12.0), &mut o).unwrap_err().contains("will not sell"));
        assert!(buy(&mut g, "gunstore", "medkti", 1, &at(100.0, 12.0), &mut o).unwrap_err().contains("did you mean 'medkit'"));
        assert!(buy(&mut g, "gunstor", "medkit", 1, &at(100.0, 12.0), &mut o).unwrap_err().contains("did you mean 'gunstore'"));
        g.economy.money = 50;
        assert!(buy_with(&mut g, "gunstore", "medkit", 1, true, &at(0.0, 12.0), &mut o).unwrap_err().contains("not enough money"));
        assert_eq!(g.inventory.count("medkit"), 0);
        // disabled shop
        g.disabled.insert("gunstore".into());
        assert!(buy(&mut g, "gunstore", "medkit", 1, &at(100.0, 12.0), &mut o).is_err());
    }

    #[test]
    fn selling_and_fences() {
        let mut g = game();
        let mut o = Out::default();
        g.inventory.add("coke", 2, &mut o).unwrap();
        g.inventory.add("ring", 1, &mut o).unwrap();
        assert!(sell(&mut g, "gunstore", "coke", 1, &at(100.0, 12.0), &mut o).unwrap_err().contains("illegal"));
        assert!(o.events.iter().any(|e| e.kind == "sale_failed"));
        let r = sell(&mut g, "gunstore", "ring", 1, &at(100.0, 12.0), &mut o).unwrap();
        // value 300 x 0.5, but never more than the shop's own price for it (1)
        assert_eq!(r["price"], 1);
        // fence open at night, wraps past midnight
        assert!(sell_with(&mut g, "fence", "coke", 1, true, &at(0.0, 12.0), &mut o).unwrap_err().contains("closed"));
        let r = sell_with(&mut g, "fence", "coke", 2, true, &at(0.0, 2.0), &mut o).unwrap();
        assert_eq!(r["total"], 240);
        assert_eq!(g.economy.money, 1000 + 1 + 240);
        assert!(o.events.iter().any(|e| e.kind == "item_sold"));
    }

    #[test]
    fn faction_standing_changes_prices() {
        let mut g = game();
        let shop = g.economy.shops["gunstore"].clone();
        let st = shop.stock[0].clone();
        assert_eq!(buy_price(&g, &shop, &st).unwrap(), 500);
        let mut o = Out::default();
        g.reputation.define(&json!([{"id": "dealers", "name": "Dealers"}])).unwrap();
        g.reputation.change_faction("dealers", 20.0, &mut o).unwrap();
        assert_eq!(buy_price(&g, &shop, &st).unwrap(), 400);
        g.reputation.change_faction("dealers", 1000.0, &mut o).unwrap();
        assert_eq!(buy_price(&g, &shop, &st).unwrap(), 250); // floor 0.5
        g.reputation.change_faction("dealers", -2000.0, &mut o).unwrap();
        assert_eq!(buy_price(&g, &shop, &st).unwrap(), 750); // ceiling 1.5
    }

    #[test]
    fn debt_and_log() {
        let mut e = Economy::default();
        let mut o = Out::default();
        assert!(e.add_money(-1, "x", &mut o).is_err());
        e.configure(&json!({"max_debt": 100})).unwrap();
        e.add_money(-100, "loan", &mut o).unwrap();
        assert_eq!(e.money, -100);
        assert!(e.add_money(-1, "x", &mut o).unwrap_err().contains("debt limit"));
        for _ in 0..150 {
            e.add_money(1, "drip", &mut o).unwrap();
        }
        assert_eq!(e.log.len(), MAX_LOG);
        assert_eq!(e.log.last().unwrap().balance, 50);
        assert!(e.configure(&json!({"max_dept": 1})).unwrap_err().contains("unknown economy setting"));
    }

    #[test]
    fn clock_restock_wages_and_bills() {
        let mut g = game();
        let mut o = Out::default();
        g.economy.configure(&json!({"wages": [{"id": "job", "amount": 100, "every_hours": 24}], "bills": [{"id": "rent", "amount": 5000, "every_hours": 48}]})).unwrap();
        g.economy.tick(0.0, &at(100.0, 12.0), &mut o);
        buy(&mut g, "gunstore", "pistol", 2, &at(100.0, 12.0), &mut o).unwrap();
        assert_eq!(g.economy.in_stock("gunstore", "pistol"), Some(0));
        // 23:00 then wrap past midnight with no day counter to 12:00 = 24 hours later
        g.economy.tick(0.0, &at(0.0, 23.0), &mut o);
        g.economy.tick(0.0, &at(0.0, 12.0), &mut o);
        assert!((g.economy.game_hours - 24.0).abs() < 1e-9);
        assert_eq!(g.economy.in_stock("gunstore", "pistol"), Some(2));
        assert!(o.events.iter().any(|e| e.kind == "shop_restocked"));
        assert!(o.events.iter().any(|e| e.kind == "wage_paid"));
        let mut w = at(0.0, 12.0);
        w.day = 1.0; // a day counter now: +24 h
        g.economy.tick(0.0, &w, &mut o);
        assert!(o.events.iter().any(|e| e.kind == "bill_unpaid"));
    }

    #[test]
    fn save_round_trip() {
        let mut g = game();
        let mut o = Out::default();
        buy(&mut g, "gunstore", "pistol", 1, &at(100.0, 12.0), &mut o).unwrap();
        let v = serde_json::to_value(&g.economy).unwrap();
        let back: Economy = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        assert_eq!(back.shops["gunstore"], g.economy.shops["gunstore"]);
        assert_eq!(back.in_stock("gunstore", "pistol"), Some(1));
    }

    #[test]
    fn ops_dispatch() {
        let mut g = game();
        let mut o = Out::default();
        let v = at(100.0, 12.0);
        let r = g.call_op("shop_buy", &json!({"shop": "gunstore", "item": "medkit", "count": 2}), &v, &mut o).unwrap();
        assert_eq!(r["total"], 120);
        let s = g.call_op("shop_view", &json!({"shop": "gunstore"}), &v, &mut o).unwrap();
        assert_eq!(s["open"], true);
        assert_eq!(s["buys_from_you"][0]["item"], "medkit");
        let l = g.call_op("shop_list", &json!({}), &v, &mut o).unwrap();
        assert_eq!(l.as_array().unwrap().len(), 2);
        g.call_op("money_add", &json!({"amount": -80, "reason": "fine"}), &v, &mut o).unwrap();
        let st = g.call_op("economy_state", &json!({"log": 1}), &v, &mut o).unwrap();
        assert_eq!(st["recent"][0]["reason"], "fine");
        assert!(g.call_op("shop_sell", &json!({"shop": "nope", "item": "medkit"}), &v, &mut o).is_err());
    }
}
