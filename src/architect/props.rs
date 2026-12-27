//! Towns dressed with the props of the prop library: benches, lamps, bins and post boxes along the streets, stock and
//! machines in the yards, barriers and rubble on building sites, cannon at the gates.
//!
//! `rules/architect/props.json` lists the props (where and when each belongs) and the rules by which they are put
//! down. The models are light copies in `assets/props`, made by `tools/props/build_pack.py` and not part of the
//! repository. Without them towns keep their plain kit shapes and get only the props that are pieces of the engine's own
//! (`item`: baskets, sacks, amphorae, what the library has none of). A plan never depends on any of this: everything
//! here happens while drawing. Rooms get theirs in `indoor`.

use super::draw::Painter;
use super::furniture::{FurnSpec, furniture_unit};
use super::geom::{self, Obb};
use super::kit::{self, PropSpec};
use super::settlement::{SettlementPlan, Site};
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

pub mod indoor;

const RULES: &str = include_str!("../../rules/architect/props.json");

/// Names of these meshes start with this; the far version ends in `FAR`.
pub const MESH: &str = "arch:p:";
/// Names of the meshes of the engine's own pieces that stand outside.
const PIECE: &str = "arch:piece:";
pub const FAR: &str = "~far";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Prop {
    pub id: String,
    pub kind: String,
    /// first and last year it is seen in
    years: [i32; 2],
    /// regions it belongs to (none: everywhere)
    regions: Vec<String>,
    /// solid boxes in metres, [x, y, z, half x, half y, half z] with y from its foot (none given: its whole box)
    solids: Option<Vec<[f32; 6]>>,
    /// where its lamp hangs, from its foot
    light: Option<[f32; 3]>,
    /// most triangles close by
    tris: Option<usize>,
    /// a piece of furniture.rs or fittings*.rs instead of a model, and its width, height and depth
    item: String,
    #[serde(rename = "size")]
    item_size: [f32; 3],
    /// indoors: width, height and depth of the part that counts (its solid box) where something sticks out of it
    body: Option<[f32; 3]>,
    /// indoors: hangs on the wall, its model as high above the floor as it belongs
    base: Option<f32>,
    #[serde(skip)]
    file: PathBuf,
    #[serde(skip)]
    size: Vec3,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Rule {
    kind: String,
    /// kerb, front, side, yard, forecourt, row, square, stall, gate, site, site_gate
    spot: String,
    every_m: f32,
    /// only in streets with shops, offices or high buildings
    urban: bool,
    chance: Option<f32>,
    count: Option<[u32; 2]>,
    buildings: Vec<String>,
    trades: Vec<String>,
    categories: Vec<String>,
    not: Vec<String>,
    /// kinds of square (plaza, green, market_square, forum) it is for; none: all
    squares: Vec<String>,
    wealth: Vec<String>,
    max_floors: Option<u32>,
    from_year: Option<i32>,
    to_year: Option<i32>,
}

impl Rule {
    fn when(&self, year: i32) -> bool {
        self.from_year.is_none_or(|y| year >= y) && self.to_year.is_none_or(|y| year <= y)
    }

    fn suits(&self, b: &Site) -> bool {
        let has = |l: &[String], s: &str| l.iter().any(|x| x == s);
        !has(&self.not, &b.building)
            && (has(&self.buildings, &b.building) || has(&self.trades, &b.trade) || has(&self.categories, &b.category))
            && (self.wealth.is_empty() || has(&self.wealth, if b.tier.is_empty() { "middle" } else { &b.tier }))
            && self.max_floors.is_none_or(|n| b.floors <= n)
    }
}

/// The props there are models of, and the rules for them.
#[derive(Default)]
pub struct Pack {
    props: Vec<Prop>,
    rules: Vec<Rule>,
    indoors: indoor::Rules,
}

/// Where the models are: `AUTBOT_PROPS_DIR`, else `assets/props` in the working folder or beside the program.
pub fn folder() -> Option<PathBuf> {
    let mut l = vec![];
    if let Some(d) = std::env::var_os("AUTBOT_PROPS_DIR") {
        l.push(PathBuf::from(d));
    }
    l.push("assets/props".into());
    if let Some(d) = std::env::current_exe().ok().as_deref().and_then(|e| e.parent()) {
        l.push(d.join("assets/props"));
    }
    l.into_iter().find(|d| d.join("index.json").is_file())
}

impl Prop {
    /// What one bumps into, from the middle of the prop, `k` times its size.
    fn solid_boxes(&self, k: Vec3) -> Option<Value> {
        let cy = self.size.y * 0.5;
        let l = self.solids.as_ref().filter(|l| !l.is_empty())?;
        Some(l.iter().map(|b| json!([b[0] * k.x, (b[1] - cy) * k.y, b[2] * k.z, b[3] * k.x, b[4] * k.y, b[5] * k.z])).collect())
    }
}

impl Pack {
    fn read(rules: &str, rooms: &str, index: &Value, dir: &std::path::Path) -> Pack {
        let [v, rooms]: [Value; 2] = [rules, rooms].map(|t| serde_json::from_str(t).unwrap_or_default());
        let made: HashMap<&str, &Value> = index["props"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
        let props = [&v, &rooms].into_iter().flat_map(|v| v["props"].as_array()).flatten().filter_map(|p| {
            let mut p: Prop = serde_json::from_value(p.clone()).map_err(|e| log::warn!("props.json: {e}")).ok()?;
            if !p.item.is_empty() {
                p.size = Vec3::from(p.item_size);
                return (p.size.min_element() > 0.005).then_some(p);
            }
            if p.kind.is_empty() {
                p.kind = p.id.clone();
            }
            let m = made.get(p.id.as_str())?;
            let name = m["file"].as_str().filter(|f| !f.contains(['/', '\\', ':']))?;
            p.size = Vec3::from(serde_json::from_value::<[f32; 3]>(m["size"].clone()).ok()?);
            p.file = dir.join(name);
            (p.size.is_finite() && p.size.min_element() > 0.005 && p.size.max_element() < 200.0 && p.file.is_file()).then_some(p)
        });
        let props = props.collect();
        let rules = v["rules"].as_array().into_iter().flatten().filter_map(|r| serde_json::from_value(r.clone()).map_err(|e| log::warn!("props.json: {e}")).ok()).collect();
        Pack { props, rules, indoors: indoor::Rules::read(&rooms) }
    }

    /// The props of this machine (read once).
    pub fn get() -> &'static Pack {
        static PACK: OnceLock<Pack> = OnceLock::new();
        PACK.get_or_init(|| {
            // (tests are about the plain towns, whatever lies in the working folder)
            if cfg!(test) {
                return Pack::default();
            }
            let dir = folder().unwrap_or_default();
            let index = std::fs::read(dir.join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            Pack::read(&super::read_override("props.json", RULES), &super::read_override("props_indoor.json", indoor::RULES), &index, &dir)
        })
    }

    /// The model of this name.
    fn find(&self, id: &str) -> Option<&Prop> {
        self.models().find(|p| p.id == id)
    }

    fn models(&self) -> impl Iterator<Item = &Prop> {
        self.props.iter().filter(|p| p.item.is_empty())
    }

    /// A prop of this kind for a time and place.
    fn pick(&self, kind: &str, year: i32, region: &str, seed: u64) -> Option<&Prop> {
        let l: Vec<&Prop> = self.props.iter().filter(|p| p.kind == kind && (p.years[0]..=p.years[1]).contains(&year) && (p.regions.is_empty() || p.regions.iter().any(|r| r == region))).collect();
        (!l.is_empty()).then(|| l[(seed % l.len() as u64) as usize])
    }
}

/// The mesh of a recipe `{"p": id, "x" or "i": plain shape, "in": indoors, "far": true}` in its unit box; the plain
/// shape where there is no model (a scene made on another machine).
pub fn from_kit(k: &Value) -> Option<Mesh> {
    if let Some(piece) = k.get("piece") {
        return serde_json::from_value::<FurnSpec>(piece.clone()).ok().map(|s| furniture_unit(&s));
    }
    let far = k.get("far").is_some();
    let model = Pack::get().find(k["p"].as_str()?).and_then(|p| {
        if k.get("in").is_some() {
            return indoor::mesh(p, far);
        }
        Some(kit::unitize(crate::propmesh::load(&p.file, p.tris.unwrap_or(crate::propmesh::NEAR_TRIS), far)?, p.size, p.size.y * 0.5))
    });
    let model = model.or_else(|| k.get("x").and_then(|x| serde_json::from_value::<PropSpec>(x.clone()).ok()).map(|s| kit::prop_unit(&s)));
    model.or_else(|| k.get("i").and_then(super::interior::from_recipe))
}

/// The recipe of the far version of a prop entity's mesh.
pub fn far_recipe(data: &Value) -> Value {
    let mut kit = data["kit"].clone();
    kit["far"] = json!(true);
    json!({"kit": kit})
}

/// Whether this machine has a model of this name.
pub fn has(id: &str) -> bool {
    Pack::get().find(id.strip_suffix(indoor::INSIDE).unwrap_or(id)).is_some()
}

/// The props of this machine, for `architect_options`.
pub fn list() -> Value {
    Pack::get().models().map(|p| json!({"id": p.id, "kind": p.kind, "years": p.years, "regions": p.regions, "size": p.size.to_array()})).collect()
}

/// Make an entity whose mesh is `prop:<id>` that prop: its position is the prop's foot, its scale multiplies the real size.
pub fn by_hand(e: &mut crate::scene::Entity) -> Result<(), String> {
    let id = e.mesh.trim_start_matches("prop:").to_string();
    let pack = Pack::get();
    let Some(p) = pack.find(&id) else {
        return Err(if pack.models().next().is_none() {
            format!("there is no prop '{id}': this machine has no prop models (docs/PROPS.md says how to make them)")
        } else {
            format!("there is no prop '{id}'. architect_options lists them under 'props'")
        });
    };
    let k = Vec3::from(e.scale);
    let up = p.size.y * k.y * 0.5;
    e.position[1] += up;
    e.scale = (p.size * k).to_array();
    e.mesh = format!("{MESH}{id}");
    if e.name.is_empty() {
        e.name = p.kind.clone();
    }
    if !e.data.is_object() {
        e.data = json!({});
    }
    e.data["feature"] = json!(p.kind);
    e.data["kit"] = json!({"p": id});
    if let Some(s) = p.solid_boxes(k) {
        e.data["solids"] = s;
    }
    Ok(())
}

/// The year a plan is drawn in: its own, or one typical of its era.
pub(super) fn year_of(year: i32, era: &str) -> i32 {
    match era {
        _ if year != 0 => year,
        "prehistoric" => -5000,
        "ancient" => 100,
        "medieval" => 1250,
        "early_modern" => 1700,
        "industrial" => 1890,
        "near_future" => 2045,
        "far_future" => 2200,
        _ => 2020,
    }
}

fn mix(a: u64) -> u64 {
    let a = (a ^ (a >> 31)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (a ^ (a >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ (a >> 32)
}

/// A number that depends only on the place.
fn seed_at(p: Vec2) -> u64 {
    mix(((p.x * 10.0).round() as i64 as u64) << 32 ^ (p.y * 10.0).round() as i64 as u64 & 0xffff_ffff)
}

impl Painter<'_> {
    /// Stand a prop of this kind here (foot at `p`, turned by `yaw`, its front towards its -z). False if there is none
    /// for this time and place, or no room left in the budget.
    pub(super) fn put_prop(&mut self, kind: &str, p: Vec3, yaw: f32) -> bool {
        let pick = Pack::get().pick(kind, self.year, &self.region, seed_at(Vec2::new(p.x, p.z)) >> 8);
        pick.is_some_and(|x| self.put_model(x, p, yaw, None))
    }

    fn put_model(&mut self, x: &Prop, p: Vec3, yaw: f32, plain: Option<&PropSpec>) -> bool {
        let cy = x.size.y * 0.5;
        if !x.item.is_empty() {
            // (a few of each; its front is towards its +z, a prop's towards -z)
            let seed = seed_at(Vec2::new(p.x, p.z)) >> 8 & 3;
            let spec = FurnSpec { item: x.item.clone(), size: x.item_size, era: self.era.clone(), tier: "middle".into(), seed, ..Default::default() };
            let data = json!({"feature": x.kind, "kit": {"p": x.id, "piece": spec}});
            let name = format!("{PIECE}{}:{}:{seed}", x.id, self.era);
            return self.put_kit(&x.kind, name, move || furniture_unit(&spec), Vec3::new(p.x, p.y + cy, p.z), [yaw + 180.0, 0.0, 0.0], x.size, [1.0; 3], true, data);
        }
        let mut data = json!({"feature": x.kind, "kit": {"p": x.id}});
        if let Some(s) = plain {
            data["kit"]["x"] = json!(s);
        }
        if let Some(s) = x.solid_boxes(Vec3::ONE) {
            data["solids"] = s;
        }
        if let (Some(l), Some(at)) = (&mut self.light, x.light) {
            l.offset = [at[0], at[1] - cy, at[2]];
        }
        // (the model is loaded when something first sees it: townmesh.rs)
        self.put(&x.kind, &format!("{MESH}{}", x.id), Vec3::new(p.x, p.y + cy, p.z), [yaw, 0.0, 0.0], x.size, [1.0; 3], 0.0, x.solids.as_ref().is_none_or(|l| !l.is_empty()), data)
    }

    /// A piece of street furniture: the library's where it has one for this time and place, else the kit's shape.
    pub(super) fn put_furniture(&mut self, spec: PropSpec, p: Vec3, yaw: f32, collider: bool) -> bool {
        if let Some(x) = Pack::get().pick(&spec.kind, self.year, &self.region, spec.seed) {
            return self.put_model(x, p, yaw, Some(&spec));
        }
        let (_, size, cy) = kit::prop_m(&spec);
        let data = json!({"feature": spec.kind, "kit": {"x": spec}});
        let (key, kind) = (spec.key(), spec.kind.clone());
        self.put_kit(&kind, key, move || kit::prop_unit(&spec), Vec3::new(p.x, p.y + cy, p.z), [yaw, 0.0, 0.0], size, [1.0; 3], collider, data)
    }
}

// ------------------------------------------------------------------ dressing a town

enum Thing {
    Building(usize, Obb),
    Road(Vec2, Vec2, f32),
    Taken(Obb),
}

/// What stands where, in cells of 24 m.
struct Place(HashMap<(i32, i32), Vec<std::rc::Rc<Thing>>>);

impl Place {
    const CELL: f32 = 24.0;

    fn add(&mut self, lo: Vec2, hi: Vec2, t: Thing) {
        let (a, b) = ((lo / Self::CELL).floor().as_ivec2(), (hi / Self::CELL).floor().as_ivec2());
        let t = std::rc::Rc::new(t);
        for x in a.x..=b.x {
            for y in a.y..=b.y {
                self.0.entry((x, y)).or_default().push(t.clone());
            }
        }
    }

    fn take(&mut self, o: Obb) {
        let r = Vec2::splat(o.half.length());
        self.add(o.c - r, o.c + r, Thing::Taken(o));
    }

    /// Whether this box touches no road, building (but `own`) or other thing.
    fn free(&self, o: &Obb, own: Option<usize>) -> bool {
        let r = Vec2::splat(o.half.length());
        let (a, b) = (((o.c - r) / Self::CELL).floor().as_ivec2(), ((o.c + r) / Self::CELL).floor().as_ivec2());
        (a.x..=b.x).all(|x| {
            (a.y..=b.y).all(|y| {
                self.0.get(&(x, y)).is_none_or(|l| {
                    l.iter().all(|t| match &**t {
                        Thing::Building(id, b) => Some(*id) == own || !b.overlaps(o),
                        Thing::Road(p, q, w) => !o.hits_segment(*p, *q, *w),
                        Thing::Taken(t) => !t.overlaps(o),
                    })
                })
            })
        })
    }

    /// Whether the nearest building within 30 m makes this a town street.
    fn urban(&self, p: Vec2, plan: &SettlementPlan) -> bool {
        let c = (p / Self::CELL).floor().as_ivec2();
        let mut best = (30.0f32, false);
        for x in c.x - 1..=c.x + 1 {
            for y in c.y - 1..=c.y + 1 {
                for t in self.0.get(&(x, y)).into_iter().flatten() {
                    if let Thing::Building(id, o) = &**t {
                        let d = o.distance(p);
                        if d < best.0 {
                            let b = &plan.buildings[*id];
                            best = (d, matches!(b.category.as_str(), "commercial" | "civic" | "leisure" | "transport") || b.floors >= 4);
                        }
                    }
                }
            }
        }
        best.1
    }
}

struct Dresser<'a, 'p, 'e> {
    pt: &'p mut Painter<'e>,
    pack: &'a Pack,
    place: Place,
}

impl<'a> Dresser<'a, '_, '_> {
    /// Put a prop with its middle here if there is room; `yaw` in degrees.
    fn put(&mut self, x: &'a Prop, c: Vec2, yaw: f32, own: Option<usize>, lift: f32) -> bool {
        let o = Obb { c, half: Vec2::new(x.size.x, x.size.z) * 0.5, angle: yaw.to_radians() };
        if !self.place.free(&o, own) {
            return false;
        }
        // on ground that is about level, and dry
        let h = o.corners().map(|q| self.pt.e.ground(q.x, q.y));
        let (lo, hi) = (h.iter().copied().fold(f32::MAX, f32::min), h.iter().copied().fold(f32::MIN, f32::max));
        if hi - lo > 0.12 + 0.18 * o.half.length() || self.pt.e.water_here(c.x, c.y).is_some() {
            return false;
        }
        let y = self.pt.e.ground(c.x, c.y).min((lo + hi) * 0.5);
        self.place.take(o.grow(0.12));
        self.pt.put_model(x, Vec3::new(c.x, y + lift, c.y), yaw, None)
    }

    fn pick(&self, kind: &str, seed: u64) -> Option<&'a Prop> {
        self.pack.pick(kind, self.pt.year, &self.pt.region, seed)
    }

    fn at_building(&mut self, r: &Rule, id: usize, b: &Site, seed: u64) {
        let mut d = geom::Rng::new(seed);
        if !d.chance(r.chance.unwrap_or(1.0)) {
            return;
        }
        let n = r.count.map_or(1, |c| d.int(c[0] as i64, c[1] as i64) as usize);
        let Some(first) = self.pick(&r.kind, d.next_u64()) else { return };
        let o = b.obb;
        let (hx, hz) = (o.half.x, o.half.y);
        let yaw = b.angle_deg;
        let own = Some(id);
        // (paving and garden paths lie a little over the ground)
        let lift = 0.05;
        // the steps and the terrace before the door
        let mut steps = 1.2f32;
        if matches!(r.spot.as_str(), "front" | "row" | "forecourt") {
            for t in kit::approach(&super::draw::seated_spec(self.pt.e, b)) {
                self.place.take(Obb { c: o.to_world(Vec2::new(t.centre.x, t.centre.z)), half: Vec2::new(t.half.x, t.half.z), angle: o.angle });
                steps = steps.max(-hz - (t.centre.z - t.half.z));
            }
        }
        match r.spot.as_str() {
            "front" => {
                let side = if d.chance(0.5) { 1.0 } else { -1.0 };
                let mut s = side;
                let mut x = 1.35;
                let mut left = n;
                let mut tries = 0;
                while left > 0 && tries < 12 {
                    tries += 1;
                    let p = self.pick(&r.kind, d.next_u64()).unwrap_or(first);
                    let w = p.size.x * 0.5;
                    if x + w > hx - 0.15 {
                        if s != side {
                            break;
                        }
                        (s, x) = (-side, 1.35);
                        continue;
                    }
                    if self.put(p, o.to_world(Vec2::new(s * (x + w), -hz - p.size.z * 0.5 - 0.12)), yaw, own, lift) {
                        left -= 1;
                        x += p.size.x + 0.1;
                    } else {
                        x += 0.8;
                    }
                }
            }
            "side" | "yard" => {
                // along the back wall, else along a flank; big things stand off the wall
                let flank = |s: f32| (Vec2::new(s, 0.0), hx, hz, if s > 0.0 { 90.0 } else { -90.0 });
                let s = if d.chance(0.5) { 1.0 } else { -1.0 };
                let walls = if r.spot == "side" { vec![flank(s), flank(-s)] } else { vec![(Vec2::Y, hz, hx, 180.0), flank(s), flank(-s)] };
                let mut left = n;
                for (out, reach, half, turn) in walls {
                    let run = out.perp();
                    let mut x = -half + 0.3 + d.f() * half * 0.9;
                    let mut tries = 0;
                    while left > 0 && tries < 14 {
                        tries += 1;
                        let p = self.pick(&r.kind, d.next_u64()).unwrap_or(first);
                        let w = p.size.x * 0.5;
                        if x + w > half - 0.2 {
                            break;
                        }
                        let gap = if p.size.max_element() > 2.0 { 1.0 } else { 0.18 + d.f() * 0.15 };
                        let c = o.to_world(out * (reach + gap + p.size.z * 0.5) + run * (x + w));
                        // (goods are set down by hand: not all square to the wall)
                        let skew = if p.size.max_element() < 1.3 { (d.f() - 0.5) * 16.0 } else { 0.0 };
                        let inside = b.lot.is_none_or(|l| l.grow(0.1).contains(c));
                        if inside && self.put(p, c, yaw + turn + skew, own, 0.0) {
                            left -= 1;
                            x += p.size.x + 0.12 + d.f() * 0.3;
                        } else {
                            x += 1.0;
                        }
                    }
                    if left == 0 {
                        break;
                    }
                }
            }
            "forecourt" => {
                for (k, z) in [(0.62, 4.0), (0.62, 2.8), (0.8, 5.5), (0.4, 1.8)] {
                    let s = if d.chance(0.5) { 1.0 } else { -1.0 };
                    if self.put(first, o.to_world(Vec2::new(s * (hx * k).max(2.4), -hz - z)), yaw, own, 0.0) {
                        break;
                    }
                }
            }
            "row" => {
                for i in 0..n {
                    let x = (i as f32 - (n as f32 - 1.0) * 0.5) * 1.6;
                    if x.abs() < 0.75 || x.abs() > hx {
                        continue;
                    }
                    self.put(first, o.to_world(Vec2::new(x, -hz - steps - 0.4)), yaw, own, lift);
                }
            }
            "site" => {
                let mut left = n;
                for _ in 0..n * 8 + 60 {
                    let q = Vec2::new((d.f() * 2.0 - 1.0) * (hx - 1.0), (d.f() * 2.0 - 1.0) * (hz - 1.0));
                    let p = self.pick(&r.kind, d.next_u64()).unwrap_or(first);
                    // (a lorry sets a container down along the fence: at any other angle few sites have the room)
                    let turn = d.f() * 360.0;
                    let turn = if p.size.x > 2.5 { (turn / 90.0).floor() * 90.0 + (turn % 90.0 - 45.0) * 0.08 } else { turn };
                    if on_open_site(o.half, q, Vec2::new(p.size.x, p.size.z), turn) && self.put(p, o.to_world(q), yaw + turn, own, 0.03) {
                        left -= 1;
                        if left == 0 {
                            break;
                        }
                    }
                }
            }
            "site_gate" => {
                for i in 0..n {
                    let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let k = (i / 2) as f32;
                    let q = if first.size.x > 2.0 { Vec2::new(s * (5.9 + k * 3.3), -hz - 0.7) } else { Vec2::new(s * (3.9 - 0.12 * k), -hz + 0.2 + k * 1.5) };
                    self.put(first, o.to_world(q), yaw, own, 0.02);
                }
            }
            _ => {}
        }
    }

    fn along_streets(&mut self, r: &Rule, plan: &SettlementPlan, salt: u64) {
        if r.every_m < 5.0 || self.pick(&r.kind, 0).is_none() {
            return;
        }
        for road in plan.roads.iter().filter(|x| !matches!(x.role.as_str(), "path" | "exit") && !matches!(x.class.as_str(), "path" | "lane" | "motorway" | "highway")) {
            let pts = road.xz();
            let len = geom::poly_len(&pts);
            let mut d = geom::Rng::new(mix(plan.seed ^ salt << 40 ^ (road.id as u64) << 8));
            let mut t = r.every_m * (0.2 + 0.7 * d.f());
            while t < len - 6.0 {
                let at = t;
                t += r.every_m * (0.75 + 0.5 * d.f());
                let (side, go, seed) = (if d.chance(0.5) { 1.0 } else { -1.0 }, d.chance(r.chance.unwrap_or(1.0)), d.next_u64());
                if !go || at < 6.0 {
                    continue;
                }
                let Some(x) = self.pick(&r.kind, seed) else { continue };
                // facing the pavement and the road, with room up and down the street or across it
                for (dt, s) in [(0.0, side), (3.0, side), (-3.0, side), (0.0, -side), (6.0, side), (-6.0, side)] {
                    let (p, tan) = geom::poly_at(&pts, (at + dt).clamp(4.0, len - 4.0));
                    let n = Vec2::new(-tan.y, tan.x) * s;
                    let q = p + n * (road.width_m * 0.5 + 0.3 + x.size.z * 0.5);
                    if r.urban && !self.place.urban(q, plan) {
                        continue;
                    }
                    if self.put(x, q, geom::seg_angle(n).to_degrees(), None, 0.0) {
                        break;
                    }
                }
            }
        }
    }

    fn on_square(&mut self, r: &Rule, s: &super::settlement::Square, seed: u64) {
        let mut d = geom::Rng::new(seed);
        let half = s.obb.half;
        if half.min_element() < 9.0 || !(r.squares.is_empty() || r.squares.contains(&s.kind)) || !d.chance(r.chance.unwrap_or(1.0)) {
            return;
        }
        let mut left = r.count.map_or(1, |c| d.int(c[0] as i64, c[1] as i64));
        for _ in 0..left * 8 {
            let Some(x) = self.pick(&r.kind, d.next_u64()) else { return };
            // beside one of the ways that cross it, facing the way
            let (across, s1, s2) = (d.chance(0.5), if d.chance(0.5) { 1.0 } else { -1.0 }, if d.chance(0.5) { 1.0f32 } else { -1.0 });
            let run = if across { half.x } else { half.y };
            let core = (half.min_element() * 0.3).clamp(5.0, 11.0) + 1.8;
            if run - 4.0 <= core {
                return;
            }
            let (t, w) = (s1 * d.range([core, run - 4.0]), s2 * (1.95 + x.size.z * 0.5));
            let (q, face) = if across { (Vec2::new(t, w), Vec2::new(0.0, -s2)) } else { (Vec2::new(w, t), Vec2::new(-s2, 0.0)) };
            let (ax, az) = s.obb.axes();
            let face = ax * face.x + az * face.y;
            if self.put(x, s.obb.to_world(q), geom::seg_angle(-face).to_degrees(), None, 0.02) {
                left -= 1;
                if left == 0 {
                    return;
                }
            }
        }
    }

    /// Goods beside the stalls of a market.
    fn by_stalls(&mut self, r: &Rule, s: &super::settlement::Square, plan: &SettlementPlan, seed: u64) {
        let mut d = geom::Rng::new(seed);
        let stalls: Vec<_> = plan.features.iter().filter(|f| f.kind == "market_stall" && s.obb.contains(Vec2::new(f.pos[0], f.pos[2]))).collect();
        if stalls.is_empty() || !d.chance(r.chance.unwrap_or(1.0)) {
            return;
        }
        let mut left = r.count.map_or(1, |c| d.int(c[0] as i64, c[1] as i64));
        for _ in 0..left * 6 {
            let Some(x) = self.pick(&r.kind, d.next_u64()) else { return };
            let f = stalls[(d.next_u64() % stalls.len() as u64) as usize];
            let o = Obb { c: Vec2::new(f.pos[0], f.pos[2]), half: Vec2::ZERO, angle: f.yaw_deg.to_radians() };
            let side = if d.chance(0.5) { 1.0 } else { -1.0 };
            // (0.35: what is kept clear round a feature)
            let at = Vec2::new(side * ((f.size[0] + x.size.x) * 0.5 + 0.55), d.range([-0.4, 0.4]));
            if self.put(x, o.to_world(at), f.yaw_deg + (d.f() - 0.5) * 14.0, None, 0.02) {
                left -= 1;
                if left == 0 {
                    return;
                }
            }
        }
    }

    fn at_gates(&mut self, r: &Rule, plan: &SettlementPlan, salt: u64) {
        for f in plan.features.iter().filter(|f| f.kind == "gatehouse") {
            let c = Vec2::new(f.pos[0], f.pos[2]);
            let mut d = geom::Rng::new(seed_at(c) ^ salt);
            if !d.chance(r.chance.unwrap_or(1.0)) {
                continue;
            }
            let out = (c - Vec2::from(plan.centre)).normalize_or(Vec2::Y);
            // the axis of the passage that points away from the town
            let (ax, az) = Obb { c, half: Vec2::ONE, angle: f.yaw_deg.to_radians() }.axes();
            let (out, along) = if az.dot(out) >= 0.0 { (az, ax) } else { (-az, ax) };
            for i in 0..r.count.map_or(1, |c| d.int(c[0] as i64, c[1] as i64)) {
                let Some(x) = self.pick(&r.kind, d.next_u64()) else { return };
                let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                // guns cover the way in from beside the gate; engines wait inside the wall
                let q = if r.kind == "cannon" { c + out * (f.size[2] * 0.5 + 2.4) + along * s * (f.size[0] * 0.5 - 1.2) } else { c - out * (f.size[2] * 0.5 + 4.5) + along * s * (f.size[0] * 0.5 + 1.5) };
                self.put(x, q, geom::seg_angle(-out).to_degrees(), None, 0.0);
            }
        }
    }
}

/// Put the library's props round a town that has been drawn. `trees`, `fences`: where its trees stand and its
/// fences and hedges run.
pub(super) fn dress(pt: &mut Painter, plan: &SettlementPlan, trees: &[Vec2], fences: &[(Vec2, Vec2)]) {
    let pack = Pack::get();
    if !pack.props.is_empty() {
        dress_with(pt, plan, trees, fences, pack);
    }
}

fn dress_with(pt: &mut Painter, plan: &SettlementPlan, trees: &[Vec2], fences: &[(Vec2, Vec2)], pack: &Pack) {
    let mut place = Place(HashMap::new());
    for (i, b) in plan.buildings.iter().enumerate() {
        let r = Vec2::splat(b.obb.half.length() + 0.1);
        place.add(b.obb.c - r, b.obb.c + r, Thing::Building(i, b.obb));
    }
    for r in &plan.roads {
        let w = r.width_m * 0.5 + 0.1;
        for (c, h) in r.heads() {
            let w = h + r.drawn_sidewalk() + 0.1;
            place.add(c - w, c + w, Thing::Road(c, c + Vec2::X * 0.01, w));
        }
        for s in r.xz().windows(2) {
            // (short pieces, so that a long diagonal does not lie in every cell of its box)
            let n = (s[0].distance(s[1]) / Place::CELL).ceil().max(1.0);
            for i in 0..n as usize {
                let (a, b) = (s[0].lerp(s[1], i as f32 / n), s[0].lerp(s[1], (i + 1) as f32 / n));
                place.add(a.min(b) - w, a.max(b) + w, Thing::Road(a, b, w));
            }
        }
    }
    for f in &plan.features {
        // (stretches of ground are not in the way)
        if matches!(f.kind.as_str(), "runway" | "apron" | "parking" | "yard" | "helipad" | "pad" | "cemetery") {
            continue;
        }
        place.take(Obb { c: Vec2::new(f.pos[0], f.pos[2]), half: Vec2::new(f.size[0], f.size[2]) * 0.5 + 0.35, angle: f.yaw_deg.to_radians() });
    }
    for t in trees {
        place.take(Obb { c: *t, half: Vec2::splat(0.6), angle: 0.0 });
    }
    for &(a, b) in fences {
        place.take(Obb { c: (a + b) * 0.5, half: Vec2::new(0.35, a.distance(b) * 0.5), angle: geom::seg_angle(b - a) });
    }
    // the ways to the doors stay open
    for b in &plan.buildings {
        let o = b.obb;
        place.take(Obb { c: o.to_world(Vec2::new(0.0, -o.half.y - 1.3)), half: Vec2::new(0.75, 1.25), angle: o.angle });
    }
    let mut dr = Dresser { pt, pack, place };
    let year = dr.pt.year;
    for (k, r) in pack.rules.iter().enumerate().filter(|(_, r)| r.when(year)) {
        let salt = mix(k as u64 + 1);
        if dr.pick(&r.kind, 0).is_none() {
            continue;
        }
        match r.spot.as_str() {
            "kerb" => dr.along_streets(r, plan, k as u64 + 1),
            "gate" => dr.at_gates(r, plan, salt),
            "stall" => {
                for s in plan.squares.iter().filter(|s| r.squares.is_empty() || r.squares.contains(&s.kind)) {
                    dr.by_stalls(r, s, plan, seed_at(Vec2::from(s.centre)) ^ salt);
                }
            }
            "square" => {
                for s in &plan.squares {
                    dr.on_square(r, s, seed_at(Vec2::from(s.centre)) ^ salt);
                }
            }
            spot => {
                let site = spot.starts_with("site");
                for (i, b) in plan.buildings.iter().enumerate() {
                    if if site { b.form == "construction_site" } else { b.form != "construction_site" && !b.stilts && r.suits(b) } {
                        dr.at_building(r, i, b, mix(b.seed ^ salt));
                    }
                }
            }
        }
    }
}

/// Whether a thing of this size (width, depth), turned so far, stands inside the fence of a building site of this half
/// size, clear of the frame that goes up in the middle, its crane, its cabins and the way in from the gate (draw_open_site).
fn on_open_site(site: Vec2, at: Vec2, size: Vec2, turn_deg: f32) -> bool {
    let b = Obb { c: at, half: size * 0.5, angle: turn_deg.to_radians() };
    let near = |c: Vec2, h: Vec2| b.overlaps(&Obb { c, half: h, angle: 0.0 });
    b.corners().iter().all(|q| q.x.abs() < site.x - 0.75 && q.y.abs() < site.y - 0.75)
        && !near(Vec2::new(0.0, site.y * 0.1), Vec2::new(site.x * 0.6 + 0.6, site.y * 0.55 + 1.6))
        && !near(Vec2::new(site.x * 0.8, -site.y * 0.22), Vec2::splat(2.2))
        && !near(Vec2::new(0.0, -site.y * 0.5), Vec2::new(3.4, site.y * 0.5))
        // the two cabins by the gate
        && !near(Vec2::new(5.0 - site.x, 5.5 - site.y), Vec2::new(1.6, 4.8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> Pack {
        // every prop of the catalogue, as if its model were there
        let v: Value = serde_json::from_str(RULES).unwrap();
        let dir = std::env::temp_dir().join(format!("autbot_props_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.glb"), "x").unwrap();
        let index: Vec<Value> = v["props"].as_array().unwrap().iter().map(|p| json!({"id": p["id"], "file": "a.glb", "size": [0.6, 1.0, 0.5]})).collect();
        Pack::read(RULES, "", &json!({"props": index}), &dir)
    }

    #[test]
    fn the_catalogue_is_sound() {
        let v: Value = serde_json::from_str(RULES).unwrap();
        let p = pack();
        assert_eq!(p.props.len(), v["props"].as_array().unwrap().len(), "an entry cannot be read");
        assert_eq!(p.rules.len(), v["rules"].as_array().unwrap().len());
        let regions: Value = serde_json::from_str(include_str!("../../rules/architect/regions.json")).unwrap();
        let buildings: Value = serde_json::from_str(include_str!("../../rules/architect/buildings.json")).unwrap();
        let trades: Value = serde_json::from_str(include_str!("../../rules/architect/trades.json")).unwrap();
        let known = |v: &Value, k: &str| v.get(k).is_some() || v.as_object().unwrap().values().any(|x| x.get(k).is_some());
        for x in &p.props {
            assert!(x.years[0] < x.years[1], "{}", x.id);
            assert!(x.regions.iter().all(|r| known(&regions, r)), "{}: region", x.id);
            assert_eq!(p.props.iter().filter(|y| y.id == x.id).count(), 1, "{} twice", x.id);
        }
        for r in &p.rules {
            assert!(p.props.iter().any(|x| x.kind == r.kind), "no prop of kind {}", r.kind);
            assert!(["kerb", "front", "side", "yard", "forecourt", "row", "square", "stall", "gate", "site", "site_gate"].contains(&r.spot.as_str()), "{}", r.spot);
            assert!(r.buildings.iter().chain(&r.not).all(|b| known(&buildings, b)), "{}: building {:?}", r.kind, r.buildings);
            assert!(r.trades.iter().all(|t| known(&trades, t)), "{}: trade {:?}", r.kind, r.trades);
            assert!(r.squares.iter().all(|s| ["plaza", "green", "market_square", "forum"].contains(&s.as_str())), "{}: squares {:?}", r.kind, r.squares);
        }
    }

    #[test]
    fn a_container_stays_inside_the_fence_of_a_site() {
        let (site, size) = (Vec2::new(20.0, 16.0), Vec2::new(7.0, 2.35));
        // (seven metres long: along the fence there is room, square to it the end would stand in the street)
        assert!(on_open_site(site, Vec2::new(12.0, -13.5), size, 0.0));
        assert!(!on_open_site(site, Vec2::new(12.0, -13.5), size, 90.0));
        assert!(!on_open_site(site, Vec2::new(0.0, -13.5), size, 0.0), "in the gate");
        assert!(!on_open_site(site, Vec2::new(-12.0, -13.5), size, 0.0), "in the cabins");
        assert!(!on_open_site(site, Vec2::new(0.0, 2.0), Vec2::ONE, 0.0), "in the frame");
        assert!(on_open_site(site, Vec2::new(-17.0, 3.0), Vec2::ONE, 30.0));
    }

    #[test]
    fn props_keep_to_their_time_and_place() {
        let p = pack();
        assert!(p.pick("mailbox", 1955, "north_america", 3).is_some());
        assert!(p.pick("mailbox", 1955, "east_asia", 3).is_none());
        assert!(p.pick("mailbox", 1250, "north_america", 3).is_none());
        assert_eq!(p.pick("drum", 1950, "western_europe", 9).unwrap().id, "oil_drum_50s");
        assert_eq!(p.pick("drum", 2020, "western_europe", 9).unwrap().id, "drum_modern");
        assert!(p.pick("street_light", 1955, "north_america", 0).is_none(), "the lamp with an LED head is of our time");
    }

    #[test]
    fn old_towns_have_things_to_stand_about() {
        // of the engine's own pieces, so on machines without the models too
        let p = Pack::read(RULES, "{}", &json!({}), std::path::Path::new(""));
        assert!(p.models().next().is_none());
        for (year, region) in [(100, "mediterranean"), (1250, "western_europe"), (1250, "middle_east"), (1700, "east_asia")] {
            let n = p.rules.iter().filter(|r| r.when(year)).filter_map(|r| p.pick(&r.kind, year, region, 0)).map(|x| &x.id).collect::<std::collections::HashSet<_>>().len();
            assert!(n >= 8, "{year} {region}: {n}");
        }
        for x in &p.props {
            let s = FurnSpec { item: x.item.clone(), size: x.item_size, era: "medieval".into(), ..Default::default() };
            let m = from_kit(&json!({"p": x.id, "piece": s})).unwrap();
            assert!(!m.indices.is_empty() && m.indices.len() < 60_000, "{}: {} indices", x.id, m.indices.len());
        }
    }

    #[test]
    fn solids_grow_with_the_prop() {
        let p = pack();
        let x = p.props.iter().find(|x| x.solids.as_ref().is_some_and(|l| !l.is_empty())).unwrap();
        let (a, b) = (x.solid_boxes(Vec3::ONE).unwrap(), x.solid_boxes(Vec3::splat(2.0)).unwrap());
        assert_eq!(a[0][1].as_f64().unwrap() * 2.0, b[0][1].as_f64().unwrap());
        assert!(x.solids.as_ref().unwrap()[0][1] > a[0][1].as_f64().unwrap() as f32, "measured from the middle, not the foot");
    }

    #[test]
    fn nothing_is_put_in_a_road_or_a_house() {
        let mut p = Place(HashMap::new());
        p.add(Vec2::new(-50.0, -4.0), Vec2::new(50.0, 4.0), Thing::Road(Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0), 4.0));
        let house = Obb { c: Vec2::new(0.0, 12.0), half: Vec2::new(5.0, 5.0), angle: 0.0 };
        p.add(Vec2::new(-5.0, 7.0), Vec2::new(5.0, 17.0), Thing::Building(7, house));
        let at = |x: f32, y: f32| Obb { c: Vec2::new(x, y), half: Vec2::splat(0.4), angle: 0.3 };
        assert!(!p.free(&at(3.0, 3.9), None));
        assert!(p.free(&at(3.0, 5.5), None));
        assert!(!p.free(&at(3.0, 8.0), None) && p.free(&at(3.0, 8.0), Some(7)));
        p.take(at(3.0, 5.5));
        assert!(!p.free(&at(3.4, 5.6), None));
    }
}
