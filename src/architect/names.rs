//! Names for the whole engine: airlines, shipping lines, factories, shops, pubs, hotels, ships, towns, products.
//!
//! `company(kind, seed, place)` makes a name up. The same inputs always give the same name, and it fits the region and
//! the year: a baker of Pompeii is "Pistrina Felicis", one of 1890 "Barlow & Sons", an airline of 1955 "Trans-Riviera
//! Airways". An agent with a story in mind fills the lore book (tool `lore`, saved with the scene): names for a kind,
//! for one particular site, or words to build names from. What is in the book always wins. The word lists are in
//! `rules/architect/names.json`.

use super::geom::{hash_str, Rng};
use super::kit::srgb;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::{Mutex, OnceLock};

const NAMES: &str = include_str!("../../rules/architect/names.json");

/// Where and when a name is given.
#[derive(Clone, Debug, Default)]
pub struct Place {
    pub region: String,
    pub year: i32,
    /// The town it stands in ("" = one is made up when a name wants it).
    pub town: String,
    /// The id of the site or building, for the lore book's `sites` ("" = none).
    pub site: String,
}

impl Place {
    pub fn new(region: &str, year: i32, town: &str) -> Place {
        Place { region: region.into(), year, town: town.into(), site: String::new() }
    }
    pub fn of(rs: &super::RuleSet, town: &str) -> Place {
        Place::new(&rs.region, rs.year, town)
    }
    pub fn at(mut self, site: &str) -> Place {
        self.site = site.into();
        self
    }
}

/// A company, shop or place as people see it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Name {
    pub name: String,
    /// What it does, in a word or two: "Bakery", "Airline".
    pub trade: String,
    /// Two or three letters, as on a ticket or a container.
    pub code: String,
    /// Main colour, second colour and accent, "#rrggbb".
    pub colors: [String; 3],
    /// Chosen by an agent, not made up.
    pub lore: bool,
}

impl Name {
    /// Colour `i` in linear light.
    pub fn color(&self, i: usize) -> [f32; 3] {
        srgb(self.rgb(i)).to_array()
    }
    /// Colour `i` as sRGB fractions (what `Mat::new` takes).
    pub fn rgb(&self, i: usize) -> [f32; 3] {
        let h = u32::from_str_radix(self.colors[i.min(2)].trim_start_matches('#'), 16).unwrap_or(0x808080);
        [16, 8, 0].map(|s| ((h >> s) & 255) as f32 / 255.0)
    }
}

fn data() -> &'static Value {
    static D: OnceLock<Value> = OnceLock::new();
    D.get_or_init(|| serde_json::from_str(&super::read_override("names.json", NAMES)).expect("rules/architect/names.json"))
}

// ------------------------------------------------------------------ the lore book

/// {"kinds": {"airline": [name or {name, trade, code, colors}]}, "sites": {"<site id>": the same}, "words": {"family": [..]}}
static LORE: Mutex<Option<Value>> = Mutex::new(None);

fn with_lore<T>(f: impl FnOnce(&Value) -> T) -> T {
    let g = LORE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.as_ref().unwrap_or(&Value::Null))
}

pub fn lore() -> Value {
    with_lore(|l| if l.is_null() { json!({}) } else { l.clone() })
}

/// Replace the lore book (scene load; null empties it).
pub fn set_lore(v: &Value) {
    *LORE.lock().unwrap_or_else(|e| e.into_inner()) = v.as_object().filter(|o| !o.is_empty()).map(|_| v.clone());
}

/// Merge entries into the lore book. A null takes an entry out. Returns what is wrong with them, if anything.
pub fn add_lore(v: &Value) -> Result<(), String> {
    let o = v.as_object().ok_or("lore is an object: {kinds: {airline: [\"Skylark Air\"]}, sites: {\"<site id>\": \"The Gilded Eel\"}, words: {family: [\"Holt\"]}}")?;
    for (k, x) in o {
        let part = x.as_object().ok_or_else(|| format!("lore.{k} is an object"))?;
        match k.as_str() {
            "kinds" => {
                for (kind, list) in part {
                    if list.is_null() {
                        continue;
                    }
                    let entries = list.as_array().cloned().unwrap_or_else(|| vec![list.clone()]);
                    if entries.is_empty() || entries.iter().any(|e| entry(e).is_none()) {
                        return Err(format!("lore.kinds.{kind} is a list of names, or of {{name, trade?, code?, colors?: [\"#rrggbb\" x3]}}"));
                    }
                }
            }
            "sites" => {
                for (id, e) in part {
                    if !e.is_null() && entry(e).is_none() {
                        return Err(format!("lore.sites.{id} is a name, or {{name, trade?, code?, colors?}}"));
                    }
                }
            }
            "words" => {
                for (w, l) in part {
                    if !l.is_null() && l.as_array().is_none_or(|a| a.is_empty() || a.iter().any(|s| !s.is_string())) {
                        return Err(format!("lore.words.{w} is a list of words"));
                    }
                }
            }
            _ => return Err(format!("lore has kinds, sites and words, not '{k}'")),
        }
    }
    let mut all = lore();
    for (k, x) in o {
        let slot = all.as_object_mut().expect("the book is an object").entry(k.clone()).or_insert_with(|| json!({}));
        for (n, e) in x.as_object().into_iter().flatten() {
            let slot = slot.as_object_mut().expect("its parts are objects");
            if e.is_null() {
                slot.remove(n);
            } else {
                slot.insert(n.clone(), e.clone());
            }
        }
    }
    set_lore(&all);
    Ok(())
}

fn entry(v: &Value) -> Option<Name> {
    if let Some(s) = v.as_str().filter(|s| !s.trim().is_empty()) {
        return Some(Name { name: s.trim().to_string(), lore: true, ..Default::default() });
    }
    let name = v.get("name")?.as_str()?.trim().to_string();
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let mut colors: [String; 3] = Default::default();
    for (i, c) in v.get("colors").and_then(|c| c.as_array()).into_iter().flatten().take(3).enumerate() {
        colors[i] = c.as_str().filter(|c| c.len() == 7 && c.starts_with('#') && u32::from_str_radix(&c[1..], 16).is_ok())?.to_string();
    }
    (!name.is_empty()).then(|| Name { name, trade: s("trade"), code: s("code"), colors, lore: true })
}

// ------------------------------------------------------------------ making names up

/// The kind whose rules apply: itself, an alias, or the longest known kind its name contains.
fn known(kind: &str) -> Option<String> {
    let d = data();
    if d["kinds"].get(kind).is_some() {
        return Some(kind.to_string());
    }
    if let Some(a) = d["alias"][kind].as_str() {
        return Some(a.to_string());
    }
    let near = |m: &Map<String, Value>| m.keys().filter(|k| k.len() > 3 && kind.contains(k.as_str())).max_by_key(|k| k.len()).cloned();
    let k = near(d["kinds"].as_object()?);
    k.or_else(|| near(d["alias"].as_object()?).and_then(|a| d["alias"][&a].as_str().map(str::to_string)))
}

pub fn kinds() -> Vec<(String, String)> {
    data()["kinds"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v["label"].as_str().unwrap_or(k).to_string())).collect()
}

/// The list in use in `year` of a table keyed by the year from which it holds.
fn by_year<'a>(table: &'a Value, year: i32, roman: bool) -> &'a [Value] {
    if roman {
        if let Some(l) = table.get("roman").and_then(|l| l.as_array()) {
            return l;
        }
    }
    let Some(o) = table.as_object() else { return &[] };
    let mut years: Vec<(i32, &Value)> = o.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v))).collect();
    years.sort_by_key(|(y, _)| *y);
    let at = years.iter().rev().find(|(y, _)| *y <= year).or(years.first());
    at.and_then(|(_, v)| v.as_array()).map_or(&[], |v| v.as_slice())
}

fn pick<'a>(r: &mut Rng, l: &'a [Value]) -> &'a str {
    if l.is_empty() { "" } else { l[r.int(0, l.len() as i64 - 1) as usize].as_str().unwrap_or("") }
}

struct Maker<'a> {
    r: Rng,
    p: &'a Place,
    region: String,
    roman: bool,
    noun: String,
    town: String,
}

impl Maker<'_> {
    fn new<'a>(p: &'a Place, seed: u64) -> Maker<'a> {
        let d = data();
        let region = if d["regions"].get(&p.region).is_some() { p.region.as_str() } else { d["like"][&p.region].as_str().unwrap_or("western_europe") };
        Maker { r: Rng::new(seed), p, region: region.into(), roman: p.year > -500 && p.year < 500 && matches!(region, "mediterranean" | "western_europe"), noun: String::new(), town: p.town.clone() }
    }

    fn words(&self, list: &str) -> Vec<Value> {
        let own = with_lore(|l| l["words"][list].as_array().cloned());
        let d = data();
        own.or_else(|| d["regions"][&self.region][list].as_array().cloned()).or_else(|| d[list].as_array().cloned()).unwrap_or_default()
    }

    fn place(&mut self) -> String {
        let own = with_lore(|l| l["words"]["place"].as_array().cloned().unwrap_or_default());
        if !own.is_empty() {
            return pick(&mut self.r, &own).to_string();
        }
        let (a, b) = (self.words("place_a"), self.words("place_b"));
        let (a, b) = (pick(&mut self.r, &a).to_string(), pick(&mut self.r, &b).to_string());
        if a.ends_with(' ') || b.starts_with(' ') {
            return format!("{}{}", a, title(&b)).replace("  ", " ");
        }
        // two vowels or the same letter do not meet well at the joint
        let (x, y) = (a.chars().last().unwrap_or('a').to_ascii_lowercase(), b.chars().next().unwrap_or('b'));
        let v = |c: char| "aeiou".contains(c);
        if x == y || v(x) && v(y) { format!("{}{}", &a[..a.len() - x.len_utf8()], b) } else { a + b.as_str() }
    }

    fn token(&mut self, t: &str) -> String {
        let one = |s: &mut Self, l: &str| {
            let w = s.words(l);
            pick(&mut s.r, &w).to_string()
        };
        match t {
            "family" | "family2" => {
                if self.r.chance(0.02) {
                    return format!("{}-{}", one(self, "family"), one(self, "family"));
                }
                one(self, "family").split(' ').next().unwrap_or("").to_string()
            }
            "gen" => {
                let w = data()["roman"].as_array().map_or(&[][..], |a| a.as_slice());
                w[self.r.int(0, w.len() as i64 - 1) as usize][1].as_str().unwrap_or("").to_string()
            }
            "place" => self.place(),
            "town" => {
                if self.town.is_empty() {
                    self.town = self.place();
                }
                self.town.clone()
            }
            "coined" => {
                let own = with_lore(|l| l["words"]["coined"].as_array().cloned().unwrap_or_default());
                if own.is_empty() { one(self, "coined_a") + one(self, "coined_b").as_str() } else { pick(&mut self.r, &own).to_string() }
            }
            "noun" => self.noun.clone(),
            "n" => self.r.int(2, 99).to_string(),
            l => one(self, l),
        }
    }

    fn fill(&mut self, pattern: &str) -> String {
        let mut out = String::new();
        let mut rest = pattern;
        let mut used: Vec<String> = vec![];
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('}') else { break };
            let mut w = self.token(&rest[i + 1..i + j]);
            for _ in 0..4 {
                if !used.contains(&w) {
                    break;
                }
                w = self.token(&rest[i + 1..i + j]);
            }
            out.push_str(&w);
            used.push(w);
            rest = &rest[i + j + 1..];
        }
        out + rest
    }
}

fn title(s: &str) -> String {
    let mut c = s.trim_start().chars();
    let lead = &s[..s.len() - s.trim_start().len()];
    c.next().map_or(String::new(), |f| format!("{lead}{}{}", f.to_uppercase(), c.as_str()))
}

fn code_of(name: &str, n: usize, r: &mut Rng) -> String {
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty() && !matches!(w.to_ascii_lowercase().as_str(), "the" | "of" | "and" | "s" | "co")).collect();
    let mut c: String = if words.len() >= n { words.iter().filter_map(|w| w.chars().next()).take(n).collect() } else { words.concat().chars().enumerate().filter(|(i, c)| *i == 0 || !"aeiouAEIOU".contains(*c)).map(|(_, c)| c).take(n).collect() };
    while c.len() < n {
        c.push(b"XZQKVJ"[r.int(0, 5) as usize] as char);
    }
    c.to_ascii_uppercase()
}

/// The company, shop, institution or thing of a kind at a place. `kind` may be anything: `kinds()` lists the ones with
/// their own rules, the rest borrow from the kind they resemble or are called "<town> <kind>".
pub fn company(kind: &str, seed: u64, p: &Place) -> Name {
    let d = data();
    let k = known(kind);
    let mut m = Maker::new(p, seed ^ hash_str(k.as_deref().unwrap_or(kind)));
    m.r.f();
    let def = k.as_ref().map_or(&Value::Null, |k| &d["kinds"][k]);
    let noun = pick(&mut m.r, by_year(&def["noun"], p.year, m.roman)).to_string();
    let label = || title(&kind.replace('_', " "));
    m.noun = if noun.is_empty() { label() } else { noun.clone() };
    let livery = d["liveries"].as_array().map(|l| l[m.r.int(0, l.len() as i64 - 1) as usize].clone()).unwrap_or_default();
    let mut n = Name { trade: if noun.is_empty() { def["label"].as_str().map_or_else(label, str::to_string) } else { noun }, ..Default::default() };
    for i in 0..3 {
        n.colors[i] = livery[i].as_str().unwrap_or("#808080").into();
    }
    // the lore book: this very site first, then its kind
    let own = with_lore(|l| {
        let site = (!p.site.is_empty()).then(|| l["sites"].get(&p.site)).flatten().and_then(entry);
        site.or_else(|| {
            let list = l["kinds"].get(kind).or_else(|| k.as_ref().and_then(|k| l["kinds"].get(k)))?;
            match list.as_array() {
                Some(a) if !a.is_empty() => entry(&a[(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33) as usize % a.len()]),
                _ => entry(list),
            }
        })
    });
    if let Some(o) = own {
        n.lore = true;
        n.name = o.name;
        n.code = o.code;
        if !o.trade.is_empty() {
            n.trade = o.trade;
        }
        for i in 0..3 {
            if !o.colors[i].is_empty() {
                n.colors[i] = o.colors[i].clone();
            }
        }
    } else {
        let patterns = by_year(&d["groups"][def["group"].as_str().unwrap_or("public")], p.year, m.roman);
        let avoid = d["avoid"].as_array().map_or(&[][..], |a| a.as_slice());
        for _ in 0..12 {
            let pat = if def.is_null() { "{town} {noun}".to_string() } else { pick(&mut m.r, patterns).to_string() };
            n.name = title(&m.fill(&pat));
            let low = n.name.to_lowercase() + " ";
            if !avoid.iter().filter_map(|a| a.as_str()).any(|a| low.contains(a)) {
                break;
            }
        }
    }
    if n.code.is_empty() {
        let len = if matches!(k.as_deref(), Some("airline" | "cargo_airline")) { 2 } else { 3 };
        n.code = code_of(&n.name, len, &mut m.r);
    }
    n
}

/// `n` different companies of one kind at a place (fewer when the lore book has fewer).
pub fn several(kind: &str, n: usize, seed: u64, p: &Place) -> Vec<Name> {
    let mut out: Vec<Name> = vec![];
    let mut codes = std::collections::HashSet::new();
    for i in 0..(n as u64 * 12 + 12) {
        if out.len() >= n {
            break;
        }
        let mut c = company(kind, seed.wrapping_add(i.wrapping_mul(0x5851_F42D_4C95_7F2D)), p);
        if out.iter().any(|o| o.name == c.name) {
            continue;
        }
        while !codes.insert(c.code.clone()) {
            // (two companies never share a code)
            let last = c.code.pop().unwrap_or('A');
            c.code.push(if last == 'Z' { 'A' } else { (last as u8 + 1) as char });
        }
        out.push(c);
    }
    out
}

/// A town or village.
pub fn town(seed: u64, region: &str, year: i32) -> String {
    company("town", seed, &Place::new(region, year, "")).name
}

/// A person: given name and family name.
pub fn person(seed: u64, region: &str, year: i32) -> String {
    let p = Place::new(region, year, "");
    let mut m = Maker::new(&p, seed ^ 0x7065_7273);
    m.r.f();
    if m.roman { format!("{} {}", pick(&mut m.r, &data()["roman"].as_array().cloned().unwrap_or_default().iter().map(|v| v[0].clone()).collect::<Vec<_>>()), "Rufus") } else { m.fill("{given} {family}") }
}

/// Handler of the tool `make_names`.
pub fn make_names(year: i32, region: &str, p: &Value) -> Result<Value, String> {
    let kind = p.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    if kind.is_empty() {
        return Ok(json!({"kinds": kinds().into_iter().collect::<std::collections::BTreeMap<_, _>>(), "note": "pass kind (any word works), with count, seed, year, region, town"}));
    }
    let n = p.get("count").and_then(|v| v.as_u64()).unwrap_or(5).clamp(1, 200) as usize;
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let town = p.get("town").and_then(|v| v.as_str()).unwrap_or("");
    let names = several(kind, n, seed, &Place::new(region, year, town));
    Ok(json!({"kind": kind, "year": year, "region": region, "rules_of": known(kind), "names": names}))
}

#[cfg(test)]
pub(crate) static LORE_TEST: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    const TRADES: &str = "bakery butcher greengrocer fishmonger grocer apothecary pharmacy bookshop clothier tailor shoemaker hardware jeweller barber cafe restaurant tavern pub wine_bar bank electronics florist potter weaver blacksmith thermopolium fuller supermarket hotel school university hospital clinic library museum theatre stadium police_station fire_station courthouse prison water_treatment power_station airline shipping_line steelworks refinery port airport ship town team brand newspaper";

    #[test]
    fn every_kind_has_a_name_in_every_age_and_region() {
        let _l = LORE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        set_lore(&Value::Null);
        for region in super::super::Library::get().regions.keys().map(|s| s.as_str()).chain(["nowhere"]) {
            for year in [-3000, 80, 1200, 1700, 1890, 1935, 1965, 2025, 2200] {
                for (k, _) in kinds() {
                    for seed in 0..6 {
                        let n = company(&k, seed, &Place::new(region, year, "Testham"));
                        assert!(n.name.len() > 2 && !n.name.contains(['{', '}']) && !n.name.contains("  ") && n.name.trim() == n.name, "{k} {year} {region}: '{}'", n.name);
                        assert!(n.code.len() >= 2 && !n.trade.is_empty() && n.colors.iter().all(|c| c.len() == 7), "{n:?}");
                    }
                }
            }
        }
        for t in TRADES.split(' ') {
            assert_eq!(known(t).as_deref(), Some(t));
        }
    }

    #[test]
    fn names_repeat_and_unknown_kinds_fall_back() {
        let _l = LORE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        set_lore(&Value::Null);
        let p = Place::new("western_europe", 1895, "Holmwick");
        assert_eq!(company("bakery", 7, &p), company("bakery", 7, &p));
        assert_ne!(company("bakery", 7, &p).name, company("bakery", 8, &p).name);
        assert_eq!(company("observatory", 1, &p).name, "Holmwick Observatory");
        assert_eq!(known("old_town_bakery").as_deref(), Some("bakery"));
        let a = several("airline", 12, 3, &Place::new("north_america", 1965, ""));
        assert_eq!(a.len(), 12);
        assert_eq!(a.iter().map(|n| &n.code).collect::<std::collections::HashSet<_>>().len(), 12);
    }

    #[test]
    fn the_lore_book_wins() {
        let _l = LORE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        set_lore(&Value::Null);
        add_lore(&json!({"kinds": {"airline": [{"name": "Skylark Air", "code": "SK", "colors": ["#112233"]}]}, "sites": {"s12": "The Gilded Eel"}, "words": {"family": ["Holt"]}})).unwrap();
        let p = Place::new("western_europe", 1990, "Holmwick");
        let a = company("airline", 5, &p);
        assert_eq!((a.name.as_str(), a.code.as_str(), a.colors[0].as_str(), a.lore), ("Skylark Air", "SK", "#112233", true));
        assert_eq!(company("pub", 5, &p.clone().at("s12")).name, "The Gilded Eel");
        assert!((0..40).any(|s| company("butcher", s, &p).name.contains("Holt")));
        assert!(add_lore(&json!({"kinds": {"airline": []}})).is_err());
        assert!(add_lore(&json!({"people": {}})).is_err());
        add_lore(&json!({"kinds": {"airline": null}})).unwrap();
        assert_ne!(company("airline", 5, &p).name, "Skylark Air");
        set_lore(&Value::Null);
    }
}
