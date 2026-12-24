//! What things are made of, how much energy it takes to break them, and which entities break by default.
//!
//! The strength of a thing is its **section** (the area that has to be cut to part it) times its material's
//! **toughness** in J/m^2. The toughness is the energy an impact test takes per area of section, not the bare
//! surface energy of a crack: bending, crushing and heat take far more than the crack does. The values are the
//! round middle of published Charpy, Izod and soft-body impact figures, checked against whole things (a window
//! pane goes at some 10 to 40 J, a one-brick wall is breached at a few kJ, a steel lamp column shears at 2 to 8 kJ).

use crate::physics::{mass_props, shape_of, Shape};
use crate::scene::Entity;
use glam::DVec3;
use serde_json::{json, Value};

/// How a material comes apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behaviour {
    /// many small sharp shards, most of them too small to simulate (glass)
    Shatter,
    /// long pieces along the grain (wood)
    Splinter,
    /// angular chunks (concrete, brick, stone, plastic)
    Chunk,
    /// bends and shears at its foot or its fixings and falls whole (metal posts, signs, bins)
    Topple,
}

impl Behaviour {
    pub fn name(self) -> &'static str {
        match self {
            Behaviour::Shatter => "shatter",
            Behaviour::Splinter => "splinter",
            Behaviour::Chunk => "chunk",
            Behaviour::Topple => "topple",
        }
    }
}

/// A material as the breaking model sees it.
#[derive(Debug)]
pub struct BreakMat {
    pub name: &'static str,
    /// energy per area of section to part it, J/m^2
    pub toughness: f64,
    /// kg/m^3
    pub density: f64,
    pub behaviour: Behaviour,
    /// usual size of a piece, m
    pub piece: f64,
    pub max_pieces: usize,
    /// how far a part of a building made of it carries sideways past its support, m
    pub span: f64,
    /// working strength in compression, slenderness allowed for, Pa
    pub strength: f64,
    /// architect kit material drawn on a broken face, and its colour (linear)
    pub inner: u32,
    pub inner_col: [f32; 3],
    /// colour of its dust
    pub dust: &'static str,
}

use crate::architect::kit;

pub const MATS: &[BreakMat] = &[
    BreakMat { name: "glass", toughness: 3.0e3, density: 2500.0, behaviour: Behaviour::Shatter, piece: 0.22, max_pieces: 24, span: 0.6, strength: 1.0e6, inner: kit::M_GLASS, inner_col: [0.72, 0.86, 0.8], dust: "#dfeeea" },
    BreakMat { name: "wood", toughness: 5.0e4, density: 600.0, behaviour: Behaviour::Splinter, piece: 0.45, max_pieces: 14, span: 3.0, strength: 3.0e6, inner: kit::M_WOOD, inner_col: [0.47, 0.3, 0.15], dust: "#a58a62" },
    BreakMat { name: "concrete", toughness: 2.5e4, density: 2400.0, behaviour: Behaviour::Chunk, piece: 0.6, max_pieces: 18, span: 3.5, strength: 8.0e6, inner: kit::M_CONCRETE, inner_col: [0.36, 0.35, 0.33], dust: "#aaa59c" },
    BreakMat { name: "brick", toughness: 5.0e3, density: 1900.0, behaviour: Behaviour::Chunk, piece: 0.5, max_pieces: 18, span: 1.2, strength: 2.0e6, inner: kit::M_MUD, inner_col: [0.42, 0.17, 0.1], dust: "#b08a74" },
    BreakMat { name: "stone", toughness: 1.2e4, density: 2650.0, behaviour: Behaviour::Chunk, piece: 0.55, max_pieces: 16, span: 1.0, strength: 5.0e6, inner: kit::M_CONCRETE, inner_col: [0.33, 0.31, 0.28], dust: "#a39c90" },
    BreakMat { name: "plaster", toughness: 2.0e3, density: 1100.0, behaviour: Behaviour::Chunk, piece: 0.5, max_pieces: 12, span: 1.2, strength: 1.0e6, inner: kit::M_PLASTER, inner_col: [0.72, 0.7, 0.66], dust: "#d8d4cc" },
    BreakMat { name: "metal", toughness: 1.0e6, density: 7850.0, behaviour: Behaviour::Topple, piece: 1.0, max_pieces: 6, span: 4.0, strength: 6.0e7, inner: kit::M_METAL, inner_col: [0.4, 0.41, 0.42], dust: "#8a8a88" },
    BreakMat { name: "plastic", toughness: 2.0e4, density: 950.0, behaviour: Behaviour::Chunk, piece: 0.3, max_pieces: 10, span: 1.0, strength: 5.0e6, inner: kit::M_PAINT, inner_col: [0.5, 0.5, 0.5], dust: "#c8c8c8" },
];

pub fn mat(name: &str) -> Option<&'static BreakMat> {
    let n = name.trim().to_lowercase();
    let n = match n.as_str() {
        "timber" | "oak" | "pine" | "cork" => "wood",
        "ice" => "glass",
        "granite" | "rock" | "marble" | "rubble" | "ashlar" => "stone",
        "iron" | "steel" | "aluminium" | "aluminum" | "metal_sheet" | "sheet_metal" => "metal",
        "mud" | "drywall" | "render" => "plaster",
        "ceramic" | "clay" => "brick",
        o => o,
    };
    MATS.iter().find(|m| m.name == n)
}

pub fn mat_names() -> Vec<&'static str> {
    MATS.iter().map(|m| m.name).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnBreak {
    /// into pieces, the way the material breaks
    Fragments,
    /// shears off and falls whole
    Topple,
    /// gone, with dust
    Vanish,
    /// stays, in the damaged state of its lifecycle
    Lifecycle,
}

pub const ON_BREAK: &[&str] = &["fragments", "topple", "vanish", "lifecycle"];

/// Which part of a structure something is (support.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartKind {
    Foundation,
    Wall,
    Column,
    Floor,
    Roof,
    Stair,
    /// carried, carries nothing: windows, furniture, lamps, railings
    Loose,
}

impl PartKind {
    pub fn from_tag(t: &str) -> Option<PartKind> {
        Some(match t {
            "foundation" => PartKind::Foundation,
            "wall" => PartKind::Wall,
            "column" | "frame" => PartKind::Column,
            "floor" => PartKind::Floor,
            "roof" => PartKind::Roof,
            "stair" => PartKind::Stair,
            "window" | "furniture" | "light" | "railing" | "door" => PartKind::Loose,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            PartKind::Foundation => "foundation",
            PartKind::Wall => "wall",
            PartKind::Column => "column",
            PartKind::Floor => "floor",
            PartKind::Roof => "roof",
            PartKind::Stair => "stair",
            PartKind::Loose => "loose",
        }
    }
    pub fn bears(self) -> bool {
        self != PartKind::Loose
    }
}

/// How one entity breaks.
#[derive(Clone, Debug)]
pub struct BreakSpec {
    pub mat: &'static BreakMat,
    /// joules that break it, before the profile's effort
    pub energy: f64,
    /// pieces to break into (0: by size)
    pub pieces: usize,
    pub on_break: OnBreak,
    /// wall thickness of a hollow thing, m (0: solid)
    pub hollow: f64,
    pub part: Option<PartKind>,
    /// an architect building in one piece (its kit mesh): it opens into parts first
    pub shell: bool,
    /// kg
    pub mass: f64,
}

/// Words in an entity's tags, name, feature or model file that say what it is: material and, for hollow or thin
/// things, the thickness of what they are made of (m).
const WORDS: &[(&[&str], &str, f64)] = &[
    // (props of the prop library whose names hold a word that means something else further down)
    (&["gas_bottles", "payphone", "soda_machine", "penny_scale", "map_totem", "fingerpost", "street_banner", "generator", "fuel_tank", "silo", "drum_rack", "cable_reel", "drinking_fountain", "farm_tap", "bicycle", "hand_truck", "radar"], "metal", 0.002),
    (&["bottle_crate", "milk_crate", "ibc", "delivery_robot"], "plastic", 0.004),
    (&["street_trash", "newspaper_bundle"], "plaster", 0.004),
    (&["fruit_stand", "flower_cart", "baggage_cart", "shoe_shine", "tanning_rack", "siege_engine"], "wood", 0.0),
    (&["window", "glass", "pane", "windscreen", "greenhouse", "mirror", "bottle"], "glass", 0.0),
    (&["bus_stop", "bus_shelter", "phone_booth"], "glass", 0.008),
    (&["crate", "barrel", "cask", "keg", "chest", "cupboard", "wardrobe", "cabinet", "bookcase", "drawer", "desk"], "wood", 0.018),
    (&["bench", "table", "chair", "stool", "fence", "gate", "pallet", "plank", "shelf", "shelve", "stall", "market_stall", "signpost", "door", "furniture", "railing", "shed", "picnic", "trellis", "ladder", "goal", "wagon_cart"], "wood", 0.0),
    (&["cardboard", "carton"], "plaster", 0.004),
    (
        &["street_light", "streetlight", "street_lamp", "streetlamp", "lamp_post", "lamppost", "lamp", "lantern", "torch", "traffic_light", "traffic_signal", "signal", "sign", "stop_sign", "pole", "flagpole", "bollard", "parking_meter", "guardrail", "post", "antenna", "scaffolding", "pump", "standpipe"],
        "metal",
        0.004,
    ),
    (&["bin", "trash", "trash_can", "trashcan", "dustbin", "dumpster", "mailbox", "postbox", "locker", "vending", "vending_machine", "fridge", "newspaper_box", "hydrant", "drum", "oil_drum", "container"], "metal", 0.0015),
    (&["cone", "traffic_cone", "barricade", "wheelie_bin", "bucket"], "plastic", 0.004),
    (&["statue", "column", "pillar", "well", "fountain", "market_cross", "gravestone", "tombstone", "obelisk", "cistern"], "stone", 0.0),
    (&["pot", "planter", "vase", "urn", "chimney", "brick", "brick_wall"], "brick", 0.0),
    (&["barrier", "jersey_barrier", "concrete"], "concrete", 0.0),
];

/// Things that are never broken by default, whatever else they are called.
const NEVER: &[&str] = &["lod_proxy", "road", "bridge", "field", "roadnet", "runway", "apron", "parking", "yard", "cemetery", "pond", "terrain", "npc", "person", "character", "resident", "pitch_line", "player_body", "invisible", "trigger", "marker", "field_boundary", "helipad", "turning_circle"];

fn words(e: &Entity) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    let mut add = |s: &str| {
        let s = s.to_lowercase().replace(['-', ' '], "_");
        let mut toks: Vec<&str> = s.split(['_', '/', '\\', '.', ':']).filter(|t| !t.is_empty() && !t.chars().all(|c| c.is_ascii_digit())).collect();
        toks.truncate(12);
        for (i, t) in toks.iter().enumerate() {
            v.push(t.to_string());
            if t.len() > 3 && t.ends_with('s') && !t.ends_with("ss") {
                v.push(t[..t.len() - 1].to_string());
            }
            if let Some(n) = toks.get(i + 1) {
                v.push(format!("{t}_{n}"));
            }
        }
    };
    for t in &e.tags {
        // (a tag naming a group, "settlement:mill lane", says nothing about the thing)
        if !t.contains(':') {
            add(t);
        }
    }
    add(&e.name);
    for k in ["feature", "kind"] {
        if let Some(s) = e.data.get(k).and_then(Value::as_str) {
            add(s);
        }
    }
    if e.mesh.contains('.') {
        let f = e.mesh.rsplit(['/', '\\']).next().unwrap_or("");
        add(f.split('.').next().unwrap_or(""));
    }
    v
}

fn sorted(d: DVec3) -> [f64; 3] {
    let mut a = [d.x.abs().max(1e-3), d.y.abs().max(1e-3), d.z.abs().max(1e-3)];
    a.sort_by(f64::total_cmp);
    a
}

/// The longest crack one blow has to make: a wall is breached, not cut through from end to end.
const REACH: f64 = 2.0;

/// Area (m^2) that has to be cut to part a thing of these dimensions.
pub fn section(size: DVec3, hollow: f64, round: bool, post: bool) -> f64 {
    let [a, b, _] = sorted(size);
    if hollow > 0.0 {
        let t = hollow.min(a * 0.5);
        // a post has to be sheared all the way round; a crate is broken when one side of it is stove in
        let ring = 2.0 * (a.min(REACH) + b.min(REACH)) * t * if post { 1.0 } else { 0.25 };
        return if round { ring * std::f64::consts::FRAC_PI_4 } else { ring };
    }
    a * b.min(REACH) * if round { std::f64::consts::FRAC_PI_4 } else { 1.0 }
}

/// Volume of matter (m^3) in a thing of these dimensions.
pub fn matter(e: &Entity, hollow: f64) -> f64 {
    let s = DVec3::new(e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64).abs();
    let v = shape_of(&e.mesh).volume([s.x, s.y, s.z]).max(1e-6);
    if hollow > 0.0 {
        return (2.0 * (s.x * s.y + s.y * s.z + s.z * s.x) * hollow).min(v);
    }
    v
}

/// The tag that groups the parts of one structure: `building:<name>` (plan_building), or the shell an opened
/// architect building came from.
pub fn group_of(e: &Entity) -> Option<String> {
    if let Some(s) = e.data.get("part_of").and_then(Value::as_u64) {
        return Some(format!("shell:{s}"));
    }
    if e.tags.iter().any(|t| t == "lod_transient") {
        return e.tags.iter().find(|t| t.starts_with("interior:")).cloned();
    }
    e.tags.iter().find(|t| t.starts_with("building:")).cloned()
}

/// The kind of structural part an entity is, if it belongs to a structure.
pub fn part_of(e: &Entity) -> Option<PartKind> {
    group_of(e)?;
    if let Some(k) = e.data.get("part").and_then(Value::as_str) {
        return PartKind::from_tag(k);
    }
    e.tags.iter().rev().find_map(|t| PartKind::from_tag(t))
}

/// Wall material of an architect kit building, and how thick its walls are (m), hollow studs as their boards.
pub fn kit_wall(wall: &str) -> (&'static BreakMat, f64, f64) {
    let w = wall.to_lowercase();
    let has = |s: &[&str]| s.iter().any(|k| w.contains(k));
    let (m, thick, hollow) = if has(&["brick"]) {
        ("brick", 0.3, 0.0)
    } else if has(&["curtain", "glass"]) {
        ("concrete", 0.25, 0.0)
    } else if has(&["concrete"]) {
        ("concrete", 0.25, 0.0)
    } else if has(&["stone", "rubble", "ashlar", "marble"]) {
        ("stone", 0.4, 0.0)
    } else if has(&["metal", "steel", "corrugated"]) {
        ("metal", 0.15, 0.001)
    } else if has(&["timber", "wood", "siding", "board", "plank", "log", "bamboo", "wattle"]) {
        ("wood", 0.2, 0.025)
    } else {
        ("brick", 0.3, 0.0)
    };
    (mat(m).unwrap(), thick, hollow)
}

/// How an entity breaks, or None when it does not. `data.breakable` (false, true or an object {material, energy,
/// pieces, on_break}) wins over what is worked out from the material, size, mesh, tags and name.
pub fn derive(e: &Entity) -> Option<BreakSpec> {
    let ov = e.data.get("breakable");
    if ov == Some(&Value::Bool(false)) || e.mesh.starts_with("tree:") {
        return None;
    }
    let explicit = matches!(ov, Some(Value::Bool(true) | Value::Object(_)));
    let get = |k: &str| ov.and_then(|o| o.get(k));
    let size = DVec3::new(e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64).abs();
    let round = matches!(shape_of(&e.mesh), Shape::Cylinder | Shape::Cone | Shape::Sphere);
    let part = part_of(e);
    let kit = e.data.get("kit");
    let shell_spec = kit.and_then(|k| k.get("b"));

    let w = words(e);
    let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    if !explicit && part.is_none() {
        // (a model that plays clips is a character or a machine, not a pot)
        // (the rails round a field are named after the field, which is ground)
        let fence = kit.is_some_and(|k| k.get("f").is_some());
        if has(NEVER) && !fence || !e.animation.is_empty() || !e.anim_graph.is_null() || e.foot_ik {
            return None;
        }
        if kit.is_some_and(|k| ["r", "g", "m"].iter().any(|x| k.get(x).is_some())) {
            return None;
        }
    }

    // what it is made of: the override, the entity's material, what it is called
    let mut hollow = 0.0;
    let mut m: Option<&'static BreakMat> = None;
    let named = WORDS.iter().find(|(l, _, _)| has(l));
    if let Some((_, n, h)) = named {
        m = mat(n);
        hollow = *h;
    }
    if let Some(k) = part {
        let interior = !e.interior.is_empty() || e.tags.iter().any(|t| t == "lod_transient");
        (m, hollow) = match k {
            _ if e.tags.iter().any(|t| t == "window") => (mat("glass"), 0.0),
            PartKind::Foundation => (mat("concrete"), 0.0),
            PartKind::Wall if interior => (mat("plaster"), 0.0),
            PartKind::Wall => (mat("brick"), 0.0),
            PartKind::Column | PartKind::Floor => (mat("concrete"), 0.0),
            PartKind::Roof | PartKind::Stair => (mat("wood"), 0.0),
            PartKind::Loose => (mat("wood"), 0.018),
        };
    }
    if let Some(n) = e.data.get("break_mat").and_then(Value::as_str) {
        m = mat(n);
        hollow = e.data.get("break_hollow").and_then(Value::as_f64).unwrap_or(0.0);
    }
    if !e.material.is_empty() && e.data.get("break_mat").is_none() {
        match mat(&e.material) {
            Some(x) => {
                if m.is_none_or(|y| y.name != x.name) {
                    // a crate of plastic is still a crate: keep its walls thin; a solid lump stays solid
                    hollow = if hollow > 0.0 { hollow } else { 0.0 };
                }
                m = Some(x);
            }
            // rubber, water, snow, flesh, gold: nothing this model knows how to break
            None if !explicit => return None,
            None => {}
        }
    }
    let mut size = size;
    let mut shell = false;
    if let Some(b) = shell_spec {
        let (wm, thick, h) = kit_wall(b.get("wall").and_then(Value::as_str).unwrap_or(""));
        m = Some(wm);
        hollow = h;
        shell = true;
        // one bay of wall is what a blow has to get through
        size = DVec3::new(thick, 3.0, 4.0);
    } else if let Some(k) = kit.and_then(|k| k.get("w")) {
        m = mat(match k.get("material").and_then(Value::as_str).unwrap_or("") {
            "brick" => "brick",
            "mud" | "mudbrick" => "plaster",
            "timber" | "palisade" => "wood",
            _ => "stone",
        });
        hollow = 0.0;
    } else if let Some(k) = kit.and_then(|k| k.get("f")) {
        // one bay of a field boundary (its mesh is drawn at scale 1)
        (m, size) = match k.get("kind").and_then(Value::as_str).unwrap_or("") {
            "stone" => (mat("stone"), DVec3::new(0.6, 0.85, 3.0)),
            "hedge" | "bund" => return None,
            _ => (mat("wood"), DVec3::new(0.05, 0.12, 3.0)),
        };
        hollow = 0.0;
    }
    // a part cut out of a building: its box says nothing about how thick its walls are
    if let Some(t) = e.data.get("break_thick").and_then(Value::as_f64) {
        size = DVec3::new(t, 3.0, 4.0);
    }
    if let Some(n) = get("material").and_then(Value::as_str) {
        m = mat(n);
        hollow = 0.0;
    }
    if let Some(h) = get("hollow").and_then(Value::as_f64) {
        hollow = h.clamp(0.0, 10.0);
    }
    let m = match m {
        Some(m) => m,
        None if explicit => mat("concrete").unwrap(),
        None => return None,
    };
    if !explicit && part.is_none() && !shell {
        let [a, _, _] = sorted(size);
        let solid = size.x * size.y * size.z;
        // a solid block of steel, or a lump the size of a house, does not come apart
        if solid > 60.0 && hollow == 0.0 || m.name == "metal" && hollow == 0.0 && a > 0.12 {
            return None;
        }
    }
    let on_break = match get("on_break").and_then(Value::as_str) {
        Some("topple") => OnBreak::Topple,
        Some("vanish") => OnBreak::Vanish,
        Some("lifecycle") => OnBreak::Lifecycle,
        Some(_) => OnBreak::Fragments,
        None if e.lifecycle.is_some() && !explicit => OnBreak::Lifecycle,
        None if m.behaviour == Behaviour::Topple => OnBreak::Topple,
        None => OnBreak::Fragments,
    };
    // a window is 6 mm of glass, however deep the box drawn for it
    let mut cut = size;
    if m.name == "glass" && hollow == 0.0 {
        let a = sorted(size)[0];
        cut = DVec3::from_array([size.x, size.y, size.z].map(|d| if d == a { a.min(0.006) } else { d }));
    }
    // a lamp post is a tube, however far its arm reaches out of it
    let tube = (hollow > 0.0 && m.behaviour == Behaviour::Topple && size.y > 2.0 && !shell && part.is_none()).then(|| sorted(size)[0].min(size.y * 0.028));
    if let Some(d) = tube {
        cut = DVec3::new(d, size.y, d);
    }
    let energy = get("energy").and_then(Value::as_f64).filter(|x| *x > 0.0).unwrap_or_else(|| (m.toughness * section(cut, hollow, round, m.behaviour == Behaviour::Topple)).max(1.0));
    // (a building is mostly rooms: about 250 kg for every cubic metre of it)
    let mass = if shell { 250.0 * (e.scale[0] * e.scale[1] * e.scale[2]).abs() as f64 } else if e.mass > 0.0 || e.density > 0.0 || (!e.material.is_empty() && hollow == 0.0) { mass_props(e).mass } else if let Some(d) = tube { m.density * hollow * 4.0 * d * size.y * 1.3 } else { m.density * matter(e, hollow) * if m.name == "glass" && hollow == 0.0 { cut.x * cut.y * cut.z / (size.x * size.y * size.z).max(1e-9) } else { 1.0 } };
    Some(BreakSpec { mat: m, energy, pieces: get("pieces").and_then(Value::as_u64).unwrap_or(0).min(64) as usize, on_break, hollow, part, shell, mass: mass.max(0.01) })
}

/// Check `data.breakable` from outside.
pub fn check(v: &Value) -> Result<(), String> {
    let o = match v {
        Value::Null | Value::Bool(_) => return Ok(()),
        Value::Object(o) => o,
        _ => return Err("breakable is true, false or an object {material, energy, pieces, on_break, hollow}".into()),
    };
    for (k, x) in o {
        match k.as_str() {
            "material" => {
                let n = x.as_str().ok_or("breakable.material must be a name")?;
                mat(n).ok_or_else(|| format!("breakable.material '{n}' is not one of {}", mat_names().join(", ")))?;
            }
            "on_break" => {
                let n = x.as_str().unwrap_or("");
                if !ON_BREAK.contains(&n) {
                    return Err(format!("breakable.on_break must be one of {}", ON_BREAK.join(", ")));
                }
            }
            "energy" | "pieces" | "hollow" => {
                if !x.as_f64().is_some_and(|x| x >= 0.0) {
                    return Err(format!("breakable.{k} must be a number, 0 or more"));
                }
            }
            _ => return Err(format!("breakable has no field '{k}' (material, energy, pieces, on_break, hollow)")),
        }
    }
    Ok(())
}

pub fn describe() -> Value {
    json!({
        "formula": "energy to break = toughness x section (the area to be cut: thickness x width, at most 2 m of it; for hollow things the walls of one side, for posts all the way round) x prop_effort (building_effort for building parts)",
        "materials": MATS.iter().map(|m| json!({"material": m.name, "toughness_j_per_m2": m.toughness, "density": m.density, "breaks": m.behaviour.name(), "span_m": m.span})).collect::<Vec<_>>(),
        "breaks_by_default": "entities with one of these materials (or wood, stone, iron, steel, aluminium, ice... from list_materials), and entities whose tags, name, feature or model file say what they are: window, crate, barrel, bench, table, door, fence, street_light, sign, bin, bollard, statue, planter, cone...; parts and shells of architect buildings. Not: trees (see wood), roads, characters, animated models, solid steel thicker than 12 cm, solid blocks over 60 m^3.",
        "override": "data.breakable: false | true | {material, energy (J), pieces, on_break: fragments|topple|vanish|lifecycle, hollow (wall thickness, m)}",
    })
}
