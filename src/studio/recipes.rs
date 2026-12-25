//! The Create panel's recipes: what a person can make with the procedural tools, each with the few dials that
//! matter, in plain words. A recipe is data: the tool it calls, the fields it shows and how it is placed. The panel
//! in gui.rs draws any recipe; `params` turns the values into the tool's parameters. Pure data, unit-tested against
//! the tool registry, so a recipe cannot name a parameter that does not exist.

use super::chrome::Icon;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// (value, what the person reads)
pub type Choice = (String, String);
/// Choice lists that come from the engine (eras, building types, biomes...), by name.
pub type Choices = HashMap<&'static str, Vec<Choice>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// One of an engine list; the first entry is "leave it to the rules".
    Pick(&'static str),
    /// One of a fixed list: (value, label). An empty value leaves the parameter out.
    Of(&'static [(&'static str, &'static str)]),
    Text(&'static str),
    Num { lo: f64, hi: f64, def: f64, log: bool, unit: &'static str },
    Int { lo: i64, hi: i64, def: i64 },
    /// A number of people or things where 0 means "by the rules".
    Auto { hi: i64 },
    Flag(bool),
    /// A variation number with a dice button.
    Seed,
    /// The name the result is kept under.
    Name(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The tool's parameter; dots go into objects (`rule.spacing`).
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nothing to place (a planet, traffic on the roads that exist).
    None,
    /// `x` and `z`.
    Xz,
    /// One parameter holding [x, z].
    At(&'static str),
    /// `spawn.position` = [x, y, z].
    Spawn,
    /// Two clicks: [x, z] start and end.
    Line(&'static str, &'static str),
}

#[derive(Debug)]
pub struct Recipe {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub icon: Icon,
    pub about: &'static str,
    pub tool: &'static str,
    /// Parameters it always passes, as JSON.
    pub fixed: &'static str,
    pub fields: &'static [Field],
    pub place: Place,
    /// Replaces the whole landscape: asked about first.
    pub drastic: bool,
}

const fn f(key: &'static str, label: &'static str, kind: Kind) -> Field {
    Field { key, label, kind }
}

const WHERE: Kind = Kind::Pick("eras");

pub static RECIPES: &[Recipe] = &[
    Recipe {
        id: "settlement", group: "Places", title: "Town or village", icon: Icon::Town, tool: "plan_settlement", fixed: r#"{"build": true}"#, place: Place::Xz, drastic: false,
        about: "A whole place by rule: streets that follow the land, homes, shops, squares, walls, wells and fields.",
        fields: &[
            f("describe", "In words", Kind::Text("a poor fishing village in medieval Japan")),
            f("settlement", "Kind", Kind::Pick("settlements")),
            f("era", "Era", WHERE),
            f("region", "Region", Kind::Pick("regions")),
            f("wealth", "Wealth", Kind::Pick("wealth")),
            f("rules.roads.pattern", "Streets", Kind::Of(&[("", "By the rules"), ("organic", "Organic"), ("grid", "Grid"), ("radial", "Radial"), ("linear", "Along one road"), ("cul_de_sac", "Cul-de-sacs"), ("cluster", "Clustered")])),
            f("population", "People", Kind::Auto { hi: 200_000 }),
            f("find_site", "Find the best site nearby", Kind::Flag(true)),
            f("seed", "Variation", Kind::Seed),
            f("name", "Name", Kind::Name("town")),
        ],
    },
    Recipe {
        id: "city", group: "Places", title: "City", icon: Icon::City, tool: "plan_city", fixed: r#"{"build": true}"#, place: Place::Xz, drastic: false,
        about: "Districts with their own character (downtown, homes, industry, shops, parks) joined by main roads. Takes a while.",
        fields: &[
            f("describe", "In words", Kind::Text("a rich harbour city with a big downtown")),
            f("era", "Era", WHERE),
            f("region", "Region", Kind::Pick("regions")),
            f("wealth", "Wealth", Kind::Pick("wealth")),
            f("population", "People", Kind::Auto { hi: 2_000_000 }),
            f("max_buildings", "Buildings per district", Kind::Int { lo: 10, hi: 3000, def: 300 }),
            f("airport", "Airport", Kind::Flag(false)),
            f("seed", "Variation", Kind::Seed),
            f("name", "Name", Kind::Name("city")),
        ],
    },
    Recipe {
        id: "building", group: "Places", title: "Building with rooms", icon: Icon::Building, tool: "plan_building", fixed: r#"{"build": true}"#, place: Place::Xz, drastic: false,
        about: "One building with a planned interior: rooms, doors, stairs, windows and furniture, to the era's codes.",
        fields: &[
            f("building", "Type", Kind::Pick("buildings")),
            f("era", "Era", WHERE),
            f("region", "Region", Kind::Pick("regions")),
            f("wealth", "Wealth", Kind::Pick("wealth")),
            f("floors", "Floors", Kind::Auto { hi: 60 }),
            f("yaw", "Facing", Kind::Num { lo: -180.0, hi: 180.0, def: 0.0, log: false, unit: "°" }),
            f("roof", "Roof", Kind::Flag(true)),
            f("seed", "Variation", Kind::Seed),
            f("name", "Name", Kind::Name("building")),
        ],
    },
    Recipe {
        id: "road", group: "Places", title: "Road", icon: Icon::Road, tool: "plan_road", fixed: r#"{"build": true}"#, place: Place::Line("from", "to"), drastic: false,
        about: "Click where it starts, then where it ends. It finds its own way over the land, with bends, cuts and bridges.",
        fields: &[
            f("alignment", "Style", Kind::Pick("alignments")),
            f("era", "Era", WHERE),
            f("region", "Region", Kind::Pick("regions")),
            f("seed", "Variation", Kind::Seed),
            f("name", "Name", Kind::Name("road")),
        ],
    },
    Recipe {
        id: "people", group: "Life", title: "Residents", icon: Icon::People, tool: "populate_district", fixed: "{}", place: Place::None, drastic: false,
        about: "Gives a town or city its people, with homes, jobs, friends and daily routines.",
        fields: &[f("plan", "Town", Kind::Pick("plans")), f("max", "At most", Kind::Auto { hi: 20_000 }), f("seed", "Variation", Kind::Seed)],
    },
    Recipe {
        id: "roads_live", group: "Life", title: "Lanes and signals", icon: Icon::Signal, tool: "road_network_build", fixed: "{}", place: Place::None, drastic: false,
        about: "Turns a town's streets into lanes with junctions, signals, signs, crossings and parking. Traffic needs it.",
        fields: &[f("settlement", "Town", Kind::Pick("plans")), f("left_hand", "Drive on the left", Kind::Flag(false)), f("signals", "Signals and signs", Kind::Flag(true)), f("parking", "Parking", Kind::Flag(true))],
    },
    Recipe {
        id: "traffic", group: "Life", title: "Traffic", icon: Icon::Car, tool: "traffic_start", fixed: "{}", place: Place::None, drastic: false,
        about: "Fills the lanes with drivers. Build lanes and signals first.",
        fields: &[
            f("density", "Density", Kind::Num { lo: 0.0, hi: 5.0, def: 1.0, log: false, unit: "x" }),
            f("max_cars", "Cars at most", Kind::Int { lo: 1, hi: 5000, def: 400 }),
            f("parked_share", "Parked cars", Kind::Num { lo: 0.0, hi: 1.0, def: 0.3, log: false, unit: "" }),
            f("seed", "Variation", Kind::Seed),
        ],
    },
    Recipe {
        id: "person", group: "Life", title: "Person", icon: Icon::Person, tool: "create_character", fixed: "{}", place: Place::Spawn, drastic: false,
        about: "A rigged, animated person from a few words. The same words and variation give the same person.",
        fields: &[
            f("describe", "In words", Kind::Text("a tall old man with a grey beard in a jacket")),
            f("spawn.animation", "Doing", Kind::Of(&[("idle", "Standing"), ("walk", "Walking on the spot"), ("run", "Running on the spot")])),
            f("detail", "Detail", Kind::Of(&[("standard", "Standard"), ("hero", "Close-up"), ("crowd", "Crowd")])),
            f("seed", "Variation", Kind::Seed),
            f("name", "Name", Kind::Name("person")),
        ],
    },
    Recipe {
        id: "walkers", group: "Life", title: "Wanderers", icon: Icon::People, tool: "spawn_npc", fixed: "{}", place: Place::At("at"), drastic: false,
        about: "People or animals that find their own way and wander about.",
        fields: &[
            f("profile", "Who", Kind::Of(&[("walker", "People"), ("child", "Children"), ("elder", "Old people"), ("soldier", "Soldiers"), ("deer", "Deer"), ("wolf", "Wolves"), ("horse", "Horses")])),
            f("count", "How many", Kind::Int { lo: 1, hi: 200, def: 8 }),
            f("spread", "Spread", Kind::Num { lo: 0.0, hi: 200.0, def: 10.0, log: false, unit: " m" }),
            f("wander", "Wander within", Kind::Num { lo: 5.0, hi: 500.0, def: 40.0, log: true, unit: " m" }),
        ],
    },
    Recipe {
        id: "car", group: "Life", title: "Vehicle", icon: Icon::Car, tool: "vehicle_spawn", fixed: r#"{"model": "procedural"}"#, place: Place::At("position"), drastic: false,
        about: "A built-in car. BeamNG mods in the mods folder are placed with the vehicle_spawn tool (Ctrl+K).",
        fields: &[
            f("config", "Body", Kind::Of(&[("sedan", "Sedan"), ("estate", "Estate"), ("hatch", "Hatchback"), ("suv", "SUV"), ("pickup", "Pickup"), ("classic", "1960s saloon"), ("vintage", "1930 saloon"), ("delivery", "1930 delivery van"), ("van", "Van"), ("bus", "Bus"), ("omnibus", "1950s bus")])),
            f("paint", "Paint", Kind::Of(&[("", "Any"), ("#b3201f", "Red"), ("#1d4f91", "Blue"), ("#1c1e22", "Black"), ("#e8e8e4", "White"), ("#8d949c", "Silver"), ("#2f5b3a", "Green")])),
            f("yaw", "Facing", Kind::Num { lo: -180.0, hi: 180.0, def: 0.0, log: false, unit: "°" }),
        ],
    },
    Recipe {
        id: "scatter", group: "Nature", title: "Scatter", icon: Icon::Scatter, tool: "scatter", fixed: r#"{"rule": {"random_yaw": true}}"#, place: Place::Xz, drastic: false,
        about: "Many copies of one thing over an area, by slope and spacing: trees, rocks, crates, lamps.",
        fields: &[
            f("mesh", "What", Kind::Pick("meshes")),
            f("count", "How many", Kind::Int { lo: 1, hi: 5000, def: 60 }),
            f("radius", "Radius", Kind::Num { lo: 2.0, hi: 2000.0, def: 50.0, log: true, unit: " m" }),
            f("rule.spacing", "Apart at least", Kind::Num { lo: 0.0, hi: 50.0, def: 3.0, log: false, unit: " m" }),
            f("rule.max_slope_deg", "Slope at most", Kind::Num { lo: 1.0, hi: 90.0, def: 30.0, log: false, unit: "°" }),
            f("seed", "Variation", Kind::Seed),
        ],
    },
    Recipe {
        id: "effect", group: "Nature", title: "Fire, smoke, magic", icon: Icon::Spark, tool: "spawn_particles", fixed: "{}", place: Place::At("position"), drastic: false,
        about: "A particle effect that lights its surroundings.",
        fields: &[f("preset", "Effect", Kind::Pick("particles"))],
    },
    Recipe {
        id: "light", group: "Nature", title: "Light", icon: Icon::Light, tool: "spawn_light", fixed: "{}", place: Place::At("position"), drastic: false,
        about: "A lamp, torch, street light or neon sign.",
        fields: &[f("preset", "Kind", Kind::Pick("lights"))],
    },
    Recipe {
        id: "planet", group: "World", title: "New landscape", icon: Icon::Planet, tool: "set_terrain", fixed: "{}", place: Place::None, drastic: true,
        about: "Remakes the whole planet: its land, climate and plants. Undo brings the old one back.",
        fields: &[
            f("biomes", "Biomes", Kind::Pick("biomes")),
            f("shape", "Land", Kind::Pick("shapes")),
            f("flora", "Plants", Kind::Pick("floras")),
            f("seed", "Variation", Kind::Seed),
        ],
    },
    Recipe {
        id: "shape", group: "World", title: "Reshape the land", icon: Icon::Mountain, tool: "set_terrain", fixed: "{}", place: Place::None, drastic: true,
        about: "Keeps the same planet and makes its land gentler or more dramatic.",
        fields: &[
            f("shape.relief", "Relief", Kind::Num { lo: 0.1, hi: 2.0, def: 1.0, log: false, unit: "x" }),
            f("shape.ruggedness", "Roughness", Kind::Num { lo: 0.0, hi: 3.0, def: 1.0, log: false, unit: "x" }),
            f("shape.mountain_height", "Mountains", Kind::Num { lo: 0.0, hi: 3.0, def: 1.0, log: false, unit: "x" }),
            f("shape.valley_depth", "Valley depth", Kind::Num { lo: 0.0, hi: 3.0, def: 1.0, log: false, unit: "x" }),
            f("shape.flatness", "Flat ground", Kind::Num { lo: 0.1, hi: 4.0, def: 1.0, log: false, unit: "x" }),
            f("shape.cliffiness", "Cliffs", Kind::Num { lo: 0.0, hi: 4.0, def: 1.0, log: false, unit: "x" }),
            f("shape.max_slope", "Steepest slope", Kind::Num { lo: 0.0, hi: 60.0, def: 0.0, log: false, unit: "°" }),
        ],
    },
];

pub fn find(id: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|r| r.id == id)
}

/// "western_europe" -> "Western europe".
pub fn human(s: &str) -> String {
    let t = s.replace(['_', '-'], " ");
    let mut c = t.chars();
    c.next().map(|a| a.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

impl Field {
    pub fn default(&self, choices: &Choices) -> Value {
        match self.kind {
            Kind::Pick(list) => json!(choices.get(list).and_then(|c| c.first()).map(|c| c.0.clone()).unwrap_or_default()),
            Kind::Of(list) => json!(list.first().map(|c| c.0).unwrap_or("")),
            Kind::Text(_) => json!(""),
            Kind::Num { def, .. } => json!(def),
            Kind::Int { def, .. } => json!(def),
            Kind::Auto { .. } => json!(0),
            Kind::Flag(b) => json!(b),
            Kind::Seed => json!(1),
            Kind::Name(n) => json!(n),
        }
    }
}

fn put(m: &mut Map<String, Value>, key: &str, v: Value) {
    match key.split_once('.') {
        None => {
            m.insert(key.into(), v);
        }
        Some((a, rest)) => {
            let e = m.entry(a.to_string()).or_insert_with(|| json!({}));
            if !e.is_object() {
                *e = json!({});
            }
            put(e.as_object_mut().unwrap(), rest, v);
        }
    }
}

/// The tool's parameters for the values in the form. Blank texts, "by the rules" and 0 counts are left out.
pub fn params(r: &Recipe, vals: &Map<String, Value>, choices: &Choices) -> Map<String, Value> {
    let mut m = serde_json::from_str::<Value>(r.fixed).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default();
    for fd in r.fields {
        let v = vals.get(fd.key).cloned().unwrap_or_else(|| fd.default(choices));
        let skip = match fd.kind {
            Kind::Pick(_) | Kind::Of(_) | Kind::Text(_) | Kind::Name(_) => v.as_str().is_none_or(|s| s.trim().is_empty()),
            Kind::Auto { .. } => v.as_i64().unwrap_or(0) <= 0,
            _ => false,
        };
        if skip {
            continue;
        }
        let v = match fd.kind {
            // f32 dials carry noise such as 0.30000001: three decimals are plenty
            Kind::Num { .. } => json!((v.as_f64().unwrap_or(0.0) * 1000.0).round() / 1000.0),
            Kind::Text(_) | Kind::Name(_) => json!(v.as_str().unwrap_or("").trim()),
            _ => v,
        };
        put(&mut m, fd.key, v);
    }
    m
}

/// Put the clicked points into the parameters. `pts` holds one point, or two for a line.
pub fn place(r: &Recipe, m: &mut Map<String, Value>, pts: &[[f64; 3]]) {
    let rd = |v: f64| (v * 100.0).round() / 100.0;
    let Some(p) = pts.first() else { return };
    let xz = |p: &[f64; 3]| json!([rd(p[0]), rd(p[2])]);
    match r.place {
        Place::None => {}
        Place::Xz => {
            m.insert("x".into(), json!(rd(p[0])));
            m.insert("z".into(), json!(rd(p[2])));
        }
        Place::At(k) => {
            m.insert(k.into(), xz(p));
        }
        // the height is above the ground: Character Studio snaps to it
        Place::Spawn => put(m, "spawn.position", json!([rd(p[0]), 0.0, rd(p[2])])),
        Place::Line(a, b) => {
            m.insert(a.into(), xz(p));
            m.insert(b.into(), xz(pts.get(1).unwrap_or(p)));
        }
    }
}

/// How wide the thing is on the ground, for the ring under the mouse.
pub fn footprint(r: &Recipe, vals: &Map<String, Value>) -> f64 {
    let n = |k: &str| vals.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    match r.id {
        "settlement" => {
            let people = if n("population") > 0.0 { n("population") } else {
                match vals.get("settlement").and_then(Value::as_str).unwrap_or("") { "farmstead" => 15.0, "hamlet" => 80.0, "town" => 6000.0, "city" => 60_000.0, "metropolis" => 500_000.0, "suburb" => 8000.0, _ => 600.0 }
            };
            // around 60 people a hectare
            (people / 60.0 * 10_000.0 / std::f64::consts::PI).sqrt().clamp(25.0, 1500.0)
        }
        "city" => 1500.0,
        "scatter" => if n("radius") > 0.0 { n("radius") } else { 50.0 },
        "walkers" => n("spread").max(2.0),
        "building" => 10.0,
        "car" => 2.5,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_choices() -> Choices {
        [("eras", "medieval"), ("regions", "east_asia"), ("wealth", "poor"), ("settlements", "village"), ("buildings", "cottage"), ("alignments", "contour"), ("plans", "town"), ("meshes", "tree:oak"), ("particles", "fire"), ("lights", "lamp"), ("biomes", "tundra"), ("shapes", "gentle"), ("floras", "jurassic")]
            .into_iter()
            .map(|(k, v)| (k, vec![(v.to_string(), human(v))]))
            .collect()
    }

    /// Every recipe, as filled in and as first shown, is accepted by the tool it calls.
    #[test]
    fn recipes_fit_their_tools() {
        let mut ids = std::collections::HashSet::new();
        for c in [sample_choices(), Choices::new()] {
            for r in RECIPES {
                let t = crate::tools::find(r.tool).unwrap_or_else(|| panic!("{}: no tool {}", r.id, r.tool));
                let mut m = params(r, &Map::new(), &c);
                place(r, &mut m, &[[1.0, 2.0, 3.0], [100.0, 2.0, 50.0]]);
                if c.is_empty() && matches!(r.id, "building" | "effect") {
                    continue; // these need a choice from the engine
                }
                t.validate(&Value::Object(m.clone())).unwrap_or_else(|e| panic!("{}: {e} ({m:?})", r.id));
            }
        }
        for r in RECIPES {
            assert!(ids.insert(r.id), "two recipes '{}'", r.id);
            for fd in r.fields {
                let top = fd.key.split('.').next().unwrap();
                assert!(crate::tools::find(r.tool).unwrap().params.iter().any(|p| p.name == top), "{}: {} is not a parameter of {}", r.id, fd.key, r.tool);
            }
        }
    }

    #[test]
    fn blanks_are_left_out_and_dots_nest() {
        let r = find("settlement").unwrap();
        let mut v = Map::new();
        v.insert("describe".into(), json!("  "));
        v.insert("rules.roads.pattern".into(), json!("grid"));
        v.insert("population".into(), json!(0));
        let m = params(r, &v, &Choices::new());
        assert!(!m.contains_key("describe") && !m.contains_key("population") && !m.contains_key("era"));
        assert_eq!(m["rules"]["roads"]["pattern"], "grid");
        assert_eq!(m["build"], true);
        assert_eq!(human("western_europe"), "Western europe");
    }
}
