//! What each shop deals in. The trades are data (rules/architect/trades.json); every one becomes a room kind
//! `shop_<trade>`, so that the floor planner furnishes it and the validator checks it like any other room.

use super::furniture::era_index;
use super::geom::Rng;
use super::rules::{FurnItem, RuleSet, Trade};
use super::settlement::Site;
use std::collections::BTreeMap;

/// The room kind of a trade.
pub fn room_kind(trade: &str) -> String {
    format!("shop_{trade}")
}

/// Is `era` between two eras ("" = no limit)?
pub fn in_era(from: &str, to: &str, era: &str) -> bool {
    let e = era_index(era);
    (from.is_empty() || e >= era_index(from)) && (to.is_empty() || e <= era_index(to))
}

/// The furniture a room can have in this era, with the choices still open.
pub fn of_era(list: &[FurnItem], era: &str) -> Vec<FurnItem> {
    list.iter().filter(|f| f.chance > 0.0 && in_era(&f.from, &f.to, era)).cloned().collect()
}

/// Called when rules are resolved: leaves out what the era does not have and makes the shop rooms.
pub fn settle(rs: &mut RuleSet) {
    let era = rs.era.clone();
    for r in rs.rooms.values_mut() {
        r.furniture = of_era(&r.furniture, &era);
    }
    rs.trades.retain(|_, t| t.weight > 0.0 && in_era(&t.from, &t.to, &era));
    let shop = rs.rooms.get("shop").cloned().unwrap_or_default();
    for (k, t) in &mut rs.trades {
        t.furniture = of_era(&t.furniture, &era);
        let mut r = shop.clone();
        r.label = t.label.clone();
        r.furniture = t.furniture.clone();
        rs.rooms.insert(room_kind(k), r);
    }
}

fn weight(rs: &RuleSet, t: &Trade, tier: &str) -> f32 {
    t.weight * t.tiers.get(tier).copied().unwrap_or(1.0) * t.regions.get(&rs.region).copied().unwrap_or(1.0)
}

/// Draw a trade; `less(trade)` scales down what there is already.
fn draw(rs: &RuleSet, tier: &str, rng: &mut Rng, less: impl Fn(&str) -> f32) -> String {
    let w: Vec<(&String, f32)> = rs.trades.iter().map(|(k, t)| (k, weight(rs, t, tier) * less(k))).collect();
    let mut at = rng.f() * w.iter().map(|x| x.1).sum::<f32>();
    for (k, v) in &w {
        at -= v;
        if at < 0.0 {
            return k.to_string();
        }
    }
    w.last().map(|x| x.0.clone()).unwrap_or_default()
}

/// The trades of the shops in one building: the first is `first` if it is given, the others differ from it.
pub fn of_building(rs: &RuleSet, first: &str, tier: &str, seed: u64, n: usize) -> Vec<String> {
    let mut rng = Rng::new(seed ^ 0x5409);
    let mut out: Vec<String> = vec![];
    for i in 0..n {
        let t = if i == 0 && rs.trades.contains_key(first) { first.to_string() } else { draw(rs, tier, &mut rng, |k| if out.iter().any(|o| o == k) { 0.0 } else { 1.0 }) };
        out.push(t);
    }
    out
}

/// Has this kind of building a shop in it?
pub fn has_shop(rs: &RuleSet, building: &str) -> bool {
    rs.buildings.get(building).is_some_and(|b| b.program.iter().any(|p| p.room == "shop"))
}

/// Give every shop of a town its trade. A trade that is just round the corner already is unlikely to come again,
/// one that the town has several of a little less likely.
pub fn deal(rs: &RuleSet, sites: &mut [Site]) {
    let mut placed: Vec<([f32; 2], String)> = vec![];
    let mut count: BTreeMap<String, f32> = BTreeMap::new();
    for s in sites.iter_mut().filter(|s| has_shop(rs, &s.building)) {
        let near: Vec<&String> = placed.iter().filter(|(c, _)| (c[0] - s.centre[0]).hypot(c[1] - s.centre[1]) < 120.0).map(|x| &x.1).collect();
        let mut rng = Rng::new(s.seed ^ 0x71);
        // the counter of a post office sells paper and stamps, whatever its street is short of
        if s.building == "post_office" && rs.trades.contains_key("newsagent") {
            s.trade = "newsagent".into();
            continue;
        }
        s.trade = draw(rs, &s.tier, &mut rng, |k| 0.15f32.powi(near.iter().filter(|n| n.as_str() == k).count() as i32) / (1.0 + 0.5 * count.get(k).copied().unwrap_or(0.0)));
        *count.entry(s.trade.clone()).or_default() += 1.0;
        placed.push((s.centre, s.trade.clone()));
    }
}
