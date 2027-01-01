//! Draws a plan: roads, buildings, street furniture, fields and interiors become entities and kit
//! meshes. It only needs a `Canvas` (the engine, or a test bed), so a plan can be drawn anywhere.

use super::floorplan::BuildingPlan;
use super::geom::{self, Obb};
use super::junctions::Edge;
use super::settlement::{Feature, SettlementPlan};
use super::terrain::Ground;
use crate::engine::StampDef;
use crate::lights::EntityLight;
use crate::scene::Entity;
use crate::treegen::Mesh;
use glam::{Quat, Vec2, Vec3};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Where a plan is drawn: the ground under it and somewhere to put entities and meshes.
pub trait Canvas {
    fn ground(&self, x: f32, z: f32) -> f32;
    /// `ground` as a function that several threads can call at once.
    fn ground_fn(&self) -> Box<dyn Fn(f32, f32) -> f32 + Sync + '_>;
    fn water_level(&self) -> f32;
    /// Level of the water over the ground here, if there is any.
    fn water_here(&self, x: f32, z: f32) -> Option<f32> {
        let l = self.water_level();
        (self.ground(x, z) < l).then_some(l)
    }
    fn spawn(&mut self, e: Entity) -> u32;
    fn has_mesh(&self, name: &str) -> bool;
    /// Whether something placed here is seen now. The meshes of what stands far off are not made until it is
    /// (townmesh.rs, from the recipe in the entity's data): in a big city that is nearly all of them.
    fn in_view(&self, _at: Vec3) -> bool {
        true
    }
    fn add_meshes(&mut self, meshes: Vec<(String, Mesh)>);
    /// Exact local coordinates of site points in the frame of an entity standing at `origin`: the site
    /// frame curves with the planet, an entity's frame is flat, so long meshes (roads) need this.
    fn local_frame(&self, origin: Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync>;
}

// ------------------------------------------------------------------ drawing

pub(super) struct Painter<'a> {
    pub(super) e: &'a mut dyn Canvas,
    tags: Vec<String>,
    body: String,
    left: usize,
    ids: Vec<u32>,
    skipped: BTreeMap<String, u32>,
    /// building-kit meshes made for this build, uploaded together at the end
    meshes: Vec<(String, Mesh)>,
    made: std::collections::HashSet<String>,
    /// a light for the next entity put
    pub(super) light: Option<EntityLight>,
    pub(super) region: String,
    pub(super) era: String,
    /// The year it is set in (props.rs).
    pub(super) year: i32,
    /// Non-empty: parts drawn are this building's interior (world streaming keeps them in the interior layer,
    /// live only near the building) unless `shell` is set.
    interior: String,
    /// Drawing the outside of the building (exterior walls, their windows, the roof): seen from afar, so not interior.
    pub(super) shell: bool,
    /// The storeys to furnish, first and last (None: all).
    pub(super) storeys: Option<(u32, u32)>,
}

/// A number from 0 to 1 that belongs to a place (to the quarter metre).
fn place_dice(p: Vec2, k: u32) -> f32 {
    crate::noise::hashf((p.x * 4.0).round() as i32, (p.y * 4.0).round() as i32, 9100 + k)
}

/// Whether the tree planted here is a young one, still tied to its stakes.
pub(super) fn young(p: Vec2) -> bool {
    place_dice(p, 0) < 0.085
}

impl<'a> Painter<'a> {
    pub fn new(e: &'a mut dyn Canvas, tags: Vec<String>, body: String, left: usize, region: String, era: String) -> Self {
        Painter { e, tags, body, left, ids: vec![], skipped: BTreeMap::new(), meshes: vec![], made: Default::default(), light: None, year: super::props::year_of(0, &era), region, era, interior: String::new(), shell: false, storeys: None }
    }

    /// Everything drawn: the entities, and what there was no room for.
    pub(super) fn finish(mut self) -> (Vec<u32>, BTreeMap<String, u32>) {
        self.upload();
        (self.ids, self.skipped)
    }

    /// Hand the meshes made so far to the canvas, all together.
    fn upload(&mut self) {
        let meshes = std::mem::take(&mut self.meshes);
        self.e.add_meshes(meshes);
    }

    /// A tree of about `size` times its kind's full size. No two are alike: turned, taller or wider, some grown in the
    /// open and some drawn up, and one in twelve planted lately in the place of one that died.
    pub(super) fn put_tree(&mut self, mesh: &str, pos: Vec3, size: f32, data: Value) -> bool {
        let h = |k: u32| place_dice(Vec2::new(pos.x, pos.z), k);
        let mesh = match mesh {
            "tree:oak" | "tree:oak2" => ["tree:oak", "tree:oak2"][(h(1) < 0.4) as usize],
            "tree:birch" | "tree:birch2" => ["tree:birch", "tree:birch2"][(h(1) < 0.5) as usize],
            "tree:spruce" | "tree:spruce2" => ["tree:spruce", "tree:spruce2"][(h(1) < 0.5) as usize],
            m => m,
        };
        let size = size * if young(Vec2::new(pos.x, pos.z)) { 0.55 } else { 1.0 };
        let (tall, wide) = (0.86 + 0.30 * h(2), 0.88 + 0.26 * h(3));
        // (a lean of a degree or two)
        self.put("tree", mesh, pos, [h(4) * 360.0, h(5) * 3.0 - 1.5, h(6) * 3.0 - 1.5], Vec3::new(size * wide, size * tall, size * wide), [1.0; 3], 0.0, false, data)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn put(&mut self, what: &str, mesh: &str, pos: Vec3, rot: [f32; 3], scale: Vec3, color: [f32; 3], emissive: f32, collider: bool, mut data: Value) -> bool {
        let light = self.light.take();
        if self.left == 0 {
            *self.skipped.entry(what.into()).or_default() += 1;
            return false;
        }
        self.left -= 1;
        // (the recipes of its meshes are most of what a saved city takes)
        crate::world::snapshot::short(&mut data);
        // rule colours are written as people pick them (sRGB); entity colours are linear
        let color = color.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
        let mut tags = self.tags.clone();
        tags.push(what.into());
        // streets stay when the buildings along them are put away: seen from a hill, a town is its streets
        let stream = (what == "road").then_some(false);
        let interior = if self.shell { String::new() } else { self.interior.clone() };
        let id = self.e.spawn(Entity { mesh: mesh.into(), position: pos.into(), rotation: rot, scale: scale.into(), color, emissive, tags, data, collider, body: self.body.clone(), interior, light, stream, ..Default::default() });
        self.ids.push(id);
        true
    }

    /// Make (once) and place a kit mesh. `pos` is the entity position, `scale` its size.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn put_kit(&mut self, what: &str, name: String, make: impl FnOnce() -> Mesh, pos: Vec3, rot: [f32; 3], scale: Vec3, color: [f32; 3], collider: bool, data: Value) -> bool {
        self.make_mesh(what, &name, pos, make) && self.put(what, &name, pos, rot, scale, color, 0.0, collider, data)
    }

    /// `put_kit` in the mesh's own colours, glowing by `emissive`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn put_lit(&mut self, what: &str, name: String, make: impl FnOnce() -> Mesh, pos: Vec3, rot: [f32; 3], scale: Vec3, emissive: f32, collider: bool, data: Value) -> bool {
        self.make_mesh(what, &name, pos, make) && self.put(what, &name, pos, rot, scale, [1.0; 3], emissive, collider, data)
    }

    /// Make a kit mesh the first time it is used; false if it is empty. (Out of budget: `put` counts it skipped.)
    fn make_mesh(&mut self, what: &str, name: &str, at: Vec3, make: impl FnOnce() -> Mesh) -> bool {
        // (streets are seen from afar: `put`)
        if self.left > 0 && (what == "road" || self.e.in_view(at)) && !self.e.has_mesh(name) && !self.made.contains(name) {
            let m = make();
            if m.indices.is_empty() {
                return false;
            }
            self.made.insert(name.into());
            self.meshes.push((name.into(), m));
        }
        true
    }

    /// A model of `sitekit`, its mesh made if it is new: name, middle over its foot point, and size.
    pub(super) fn model(&mut self, s: &super::sitekit::SiteItem) -> (String, Vec3, Vec3) {
        let mut new = None;
        let out = super::sitedraw::ready(s, |n| self.e.has_mesh(n) || self.made.contains(n), |n, m| new = Some((n, m)));
        if let Some((n, m)) = new {
            self.made.insert(n.clone());
            self.meshes.push((n, m));
        }
        out
    }

    pub(super) fn local_frame(&self, origin: Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync> {
        self.e.local_frame(origin)
    }

    /// A box from a to b (centreline), width w and thickness t, its top following the line.
    pub(super) fn beam(&mut self, what: &str, a: Vec3, b: Vec3, w: f32, t: f32, color: [f32; 3], collider: bool) {
        let d = b - a;
        let flat = Vec2::new(d.x, d.z);
        let len = flat.length();
        if len < 0.05 && d.y.abs() < 0.05 {
            return;
        }
        let yaw = geom::seg_angle(flat).to_degrees();
        let pitch = -(d.y.atan2(len.max(1e-4))).to_degrees();
        let c = (a + b) * 0.5 - Vec3::Y * t * 0.5;
        self.put(what, "cube", c, [yaw, pitch, 0.0], Vec3::new(w, t, (len * len + d.y * d.y).sqrt() + 0.05), color, 0.0, collider, Value::Null);
    }
}

/// The region and era a plan is in (one without buildings, such as a road, carries them in its stats).
pub(super) fn place_of(plan: &SettlementPlan) -> (String, String) {
    let from_stats = |k: &str| plan.stats.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    match plan.buildings.first() {
        Some(b) => (b.region.clone(), b.era.clone()),
        None => (from_stats("region"), from_stats("era")),
    }
}

/// `field_planes`: draw each field as a flat coloured plane (a diagram look). Off by default: a flat untextured
/// card over rolling ground read as a yellow sheet with a floating edge, so fields are open cleared ground instead.
pub fn draw_settlement(e: &mut dyn Canvas, plan: &SettlementPlan, name: &str, body: String, left: usize, field_planes: bool) -> (Vec<u32>, BTreeMap<String, u32>) {
    let (region, era) = place_of(plan);
    let mut pt = Painter::new(e, vec!["architect".into(), format!("settlement:{name}")], body, left, region, era);
    pt.year = super::props::year_of(plan.year, &pt.era);
    let drives = if plan.facility.is_none() { super::yards::Drives::new(&*pt.e, &pt.era, &pt.region, plan, &|_| true) } else { Default::default() };
    for (r, drops) in plan.roads.iter().zip(drives.crossings(plan)) {
        draw_road(&mut pt, plan, r, drops);
    }
    // squares: paving draped on the ground
    for s in &plan.squares {
        if super::yards::is_lawn(&pt.era, &pt.region, &s.kind) {
            continue; // laid out as a park with the yards
        }
        // (without kerbs the stones of a square run on into the streets round it, which lie a stride off: streets.rs `old_ways`)
        let joined = plan.roads.iter().any(|r| r.role == "square" && r.drawn_sidewalk() == 0.0) && plan.squares.first().is_some_and(|q| q.centre == s.centre);
        let more = if joined { 2.0 * (super::streets::SQUARE_GAP + 1.0) } else { 0.0 };
        draw_patch(&mut pt, "square", Vec2::from(s.centre), Vec2::from(s.size) + more, s.angle_deg, square_surface(plan));
    }
    super::trails::draw_trails(&mut pt, plan);
    // walls and towers
    for w in &plan.walls {
        let wall_stuff = match w.kind.as_str() {
            k if k.contains("palisade") || k.contains("timber") => "timber".to_string(),
            k if k.contains("mud") || k.contains("earth") => "mud".to_string(),
            k if k.contains("brick") => "brick".to_string(),
            _ => "stone".to_string(),
        };
        let pts: Vec<Vec2> = w.points.iter().map(|q| Vec2::from(*q)).collect();
        let closed: Vec<Vec2> = pts.iter().copied().chain(pts.first().copied()).collect();
        // the wall runs into the flanks of its gatehouses
        let gates: Vec<(Vec2, f32)> = w
            .gates
            .iter()
            .map(|g| {
                let g = Vec2::from(*g);
                let house = plan.features.iter().find(|f| f.kind == "gatehouse" && Vec2::new(f.pos[0], f.pos[2]).distance(g) < 1.0);
                (g, house.map_or(8.0, |f| f.size[0] * 0.5 - 1.0))
            })
            .collect();
        for s in closed.windows(2).flat_map(|s| wall_runs(s[0], s[1], &gates)) {
            let len = s[0].distance(s[1]);
            let n = (len / 20.0).ceil().max(1.0) as usize;
            for i in 0..n {
                let a = s[0].lerp(s[1], i as f32 / n as f32);
                let b = s[0].lerp(s[1], (i + 1) as f32 / n as f32);
                let mid = (a + b) * 0.5;
                // the foot at the lower end, the top level; pieces overlap a little at the joints
                let ya = pt.e.ground(a.x, a.y).min(pt.e.ground(b.x, b.y)).min(pt.e.ground(mid.x, mid.y));
                let yb = pt.e.ground(a.x, a.y).max(pt.e.ground(b.x, b.y)).max(pt.e.ground(mid.x, mid.y));
                let spec = super::kit::WallSpec { kind: "wall".into(), len: ((a.distance(b) + w.thickness_m) * 2.0).round() / 2.0, height: ((w.height_m + yb - ya) * 2.0).round() / 2.0, thick: w.thickness_m, material: wall_stuff.clone(), roof: false, seed: 0 };
                let size = spec.size();
                let yaw = geom::seg_angle(b - a).to_degrees();
                let data = json!({"kit": {"w": spec}});
                let sp = spec.clone();
                pt.put_kit("wall", spec.key(), move || super::kit::wall_piece(&sp), Vec3::new(mid.x, ya + size.y * 0.5 - 1.0, mid.y), [yaw, 0.0, 0.0], size, [1.0; 3], true, data);
            }
        }
        for t in &w.towers {
            let y = pt.e.ground(t[0], t[1]);
            let spec = super::kit::WallSpec { kind: "tower".into(), len: (w.thickness_m * 3.0).max(5.0), height: w.height_m + 4.0, thick: w.thickness_m, material: wall_stuff.clone(), roof: true, seed: 0 };
            let size = spec.size();
            let data = json!({"kit": {"w": spec}});
            let sp = spec.clone();
            pt.put_kit("tower", spec.key(), move || super::kit::wall_piece(&sp), Vec3::new(t[0], y + size.y * 0.5 - 1.5, t[1]), [0.0; 3], size, [1.0; 3], true, data);
        }
    }
    // buildings: landmarks first so they survive a tight budget
    let mut order: Vec<&super::settlement::Site> = plan.buildings.iter().collect();
    order.sort_by_key(|b| (!b.landmark, b.category == "residential"));
    for b in order {
        draw_site(&mut pt, b);
    }
    let footprints: Vec<Obb> = plan.buildings.iter().map(|b| b.obb).collect();
    for f in &plan.features {
        draw_feature(&mut pt, f, &footprints, plan);
    }
    super::signs::draw_signs(&mut pt, plan, name);
    if plan.facility.is_none() {
        let (trees, fences) = super::yards::draw_yards(&mut pt, plan, &drives, None);
        super::props::dress(&mut pt, plan, &trees, &fences);
    }
    super::sitedraw::draw(&mut pt, plan);
    pt.upload();
    if !field_planes {
        for f in &plan.fields {
            draw_field(&mut pt, f);
        }
    }
    for f in plan.fields.iter().filter(|_| field_planes) {
        let c = Vec2::from(f.centre);
        let col = match f.kind.as_str() {
            "paddy" | "rice" => [0.42, 0.6, 0.35],
            "vineyard" | "orchard" => [0.35, 0.45, 0.25],
            "pasture" | "meadow" => [0.45, 0.58, 0.3],
            _ => [0.62, 0.55, 0.32],
        };
        // tilted to the best plane through the ground under it, so it neither floats nor sinks
        let a = f.angle_deg.to_radians();
        let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
        let (hw, hd) = (f.size[0] * 0.5, f.size[1] * 0.5);
        let h = |p: Vec2| pt.e.ground(p.x, p.y);
        let (hx0, hx1, hz0, hz1, h0) = (h(c - ax * hw), h(c + ax * hw), h(c - az * hd), h(c + az * hd), h(c));
        let gx = (hx1 - hx0) / (2.0 * hw).max(0.1);
        let gz = (hz1 - hz0) / (2.0 * hd).max(0.1);
        let y = (hx0 + hx1 + hz0 + hz1 + 2.0 * h0) / 6.0 + 0.1;
        let rot = [f.angle_deg, -gz.atan().to_degrees(), gx.atan().to_degrees()];
        pt.put("field", "plane", Vec3::new(c.x, y, c.y), rot, Vec3::new(f.size[0], 1.0, f.size[1]), col, 0.0, false, json!({"kind": f.kind}));
    }
    (pt.ids, pt.skipped)
}

/// The kit description of a planned building.
pub fn kit_spec(b: &super::settlement::Site) -> super::kit::KitSpec {
    let body_top = b.floor_y + b.floors as f32 * b.floor_height_m;
    let roof_h = (b.floor_y + b.height_m - body_top).max(0.0);
    let q = |x: f32, s: f32| (x / s).ceil() * s;
    super::kit::KitSpec {
        form: b.form.clone(),
        category: b.category.clone(),
        building: b.building.clone(),
        era: b.era.clone(),
        region: b.region.clone(),
        tier: b.tier.clone(),
        wall: b.wall_material.clone(),
        roof_mat: b.roof_material.clone(),
        roof: b.roof.clone(),
        w: b.size[0],
        d: b.size[1],
        floors: b.floors.max(1),
        floor_h: b.floor_height_m,
        roof_h: (roof_h * 10.0).round() / 10.0,
        // from the ground floor down to below the lowest ground under the footprint
        plinth: q(b.floor_y - b.pad.map_or(b.ground_min, |p| p - 0.4) + 0.6, 0.25),
        roof_color: b.roof_color,
        landmark: b.landmark,
        party_wall: b.party_wall,
        stilts: b.stilts,
        seed: b.seed,
        params: b.form_params.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        trade: if matches!(b.building.as_str(), "souk_shop" | "taberna") { b.trade.clone() } else { String::new() },
        door_drop: 0.0,
        ground: b.pad.filter(|_| b.category == "residential" && !b.party_wall && !b.stilts).map_or(0.0, |p| ((p - b.floor_y) * 20.0).round() / 20.0),
        sign: b.name.clone(),
        sign_rgb: if b.name.is_empty() { [0.0; 3] } else { b.sign_rgb },
        year: if b.name.is_empty() { 0 } else { b.year },
    }
}

/// `kit_spec` with how far the ground in front of the door lies below the floor (stairs lead down to it), to 0.1 m so
/// that similar houses share meshes.
pub(super) fn seated_spec(e: &mut dyn Canvas, b: &super::settlement::Site) -> super::kit::KitSpec {
    seated_on(b, &|x, z| e.ground(x, z))
}

fn seated_on(b: &super::settlement::Site, ground: &dyn Fn(f32, f32) -> f32) -> super::kit::KitSpec {
    let mut spec = kit_spec(b);
    let out = b.obb.to_world(Vec2::new(0.0, -b.obb.half.y - 1.0));
    spec.door_drop = ((b.floor_y - ground(out.x, out.y)) * 10.0).round() / 10.0;
    spec.plinth = footing(b, spec.plinth, ground);
    if spec.ground != 0.0 && !level_round(b, b.floor_y + spec.ground, ground) {
        spec.ground = 0.0;
    }
    spec
}

/// Whether the ground lies at height `y` all along the walls. The bare strip at their foot is flat (kit_building.rs `bed`):
/// where the land falls away or a street cuts into it, it would stick out of the wall like a shelf.
fn level_round(b: &super::settlement::Site, y: f32, ground: &dyn Fn(f32, f32) -> f32) -> bool {
    let h = b.obb.half + Vec2::splat(0.5);
    (0..32).all(|i| {
        let t = (i % 8) as f32 / 4.0 - 1.0;
        let p = [Vec2::new(t, -1.0), Vec2::new(1.0, t), Vec2::new(-t, 1.0), Vec2::new(-1.0, -t)][i / 8] * h;
        let p = b.obb.to_world(p);
        (ground(p.x, p.y) - y).abs() < 0.12
    })
}

/// How far the base wall goes down (m): the plan knows the plot, but the pavement beside it can lie lower, and one would
/// look in under the house there. `planned` or deeper, in steps of 0.5 m so that similar houses share meshes.
fn footing(b: &super::settlement::Site, planned: f32, ground: &dyn Fn(f32, f32) -> f32) -> f32 {
    let h = b.obb.half + Vec2::splat(0.8);
    let mut low = f32::MAX;
    for x in [-1.0f32, 0.0, 1.0] {
        for z in [-1.0f32, 0.0, 1.0] {
            if x != 0.0 || z != 0.0 {
                let p = b.obb.to_world(Vec2::new(x * h.x, z * h.y));
                low = low.min(ground(p.x, p.y));
            }
        }
    }
    let need = b.floor_y - low + 0.3;
    // (beside a quay the ground is the sea bed: there the plan's depth and a little more will do)
    let most = b.pad.map_or(0.0, |p| p - b.ground_min).max(0.0) + 3.0;
    if need <= planned { planned } else { planned + (((need - planned) * 2.0).ceil() * 0.5).min(most) }
}

/// The ground beside a house as a plane, for the dirt at the foot of its walls (entity.wgsl `over_ground`): its height
/// over `low`, the foot of the entity's box, at the left and the right end of the front and in the middle of the back, in
/// steps of 5 cm, a byte each. Never 0, which stands for not known.
fn foot_line(b: &super::settlement::Site, low: f32, ground: &dyn Fn(f32, f32) -> f32) -> u32 {
    let h = b.obb.half;
    let at = |x: f32, z: f32| {
        let p = b.obb.to_world(Vec2::new(x, z));
        ((ground(p.x, p.y) - low) * 20.0).round().clamp(0.0, 255.0) as u32
    };
    (at(-h.x, -h.y - 0.5) | at(h.x, -h.y - 0.5) << 8 | at(0.0, h.y + 0.5) << 16).max(1)
}

/// What leads up to a building's front door, for people on foot (the population's pavements).
pub struct FrontSteps {
    spec: super::kit::KitSpec,
    obb: super::geom::Obb,
    floor_y: f32,
    angle: f32,
}

/// Measure the ground at a building's door; cheap, so that the engine's frame can do it for a whole town.
pub fn front_steps(b: &super::settlement::Site, ground: &dyn Fn(f32, f32) -> f32) -> FrontSteps {
    FrontSteps { spec: seated_on(b, ground), obb: b.obb, floor_y: b.floor_y, angle: b.angle_deg.to_radians() }
}

impl FrontSteps {
    /// The drawn steps as boxes: centre, size (across, out), angle and the height of the top. Works the building's
    /// front out, a few milliseconds each: for another thread.
    pub fn boxes(&self) -> Vec<([f32; 2], [f32; 2], f32, f32)> {
        super::kit::approach(&self.spec)
            .iter()
            .map(|t| (self.obb.to_world(Vec2::new(t.centre.x, t.centre.z)).to_array(), [t.half.x * 2.0, t.half.z * 2.0], self.angle, self.floor_y + t.centre.y + t.half.y))
            .collect()
    }
}

/// The front steps, porch or terrace of a building as solid pieces, to go with its interior. They sit a hair inside the
/// drawn ones, which cover them until the player is in the doorway.
pub fn draw_approach(e: &mut dyn Canvas, b: &super::settlement::Site, tags: Vec<String>, body: String, left: usize) -> Vec<u32> {
    let spec = seated_spec(e, b);
    let mut pt = Painter::new(e, tags, body, left, b.region.clone(), b.era.clone());
    for t in super::kit::approach(&spec) {
        let c = b.obb.to_world(Vec2::new(t.centre.x, t.centre.z));
        let size = t.half * 2.0 - Vec3::new(0.02, 0.0, 0.02);
        pt.put("step", "cube", Vec3::new(c.x, b.floor_y + t.centre.y - 0.008, c.y), [b.angle_deg, 0.0, 0.0], size, t.color, 0.0, true, json!({"site": b.id}));
    }
    pt.ids
}

/// Some roads of a plan alone, and the yards of some patches of it (what stood there has changed).
pub(super) fn draw_parts(e: &mut dyn Canvas, plan: &SettlementPlan, name: &str, body: String, left: usize, roads: &[usize], patches: &std::collections::HashSet<(i32, i32)>) -> Vec<u32> {
    let of = |f: &dyn Fn(&super::settlement::Site) -> String, k: &str| plan.buildings.first().map(f).unwrap_or_else(|| plan.stats.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string());
    let mut pt = Painter::new(e, vec!["architect".into(), format!("settlement:{name}")], body, left, of(&|b| b.region.clone(), "region"), of(&|b| b.era.clone(), "era"));
    let lines: Vec<(Vec<Vec2>, f32)> = roads.iter().map(|k| (plan.roads[*k].xz(), plan.roads[*k].width_m * 0.5)).collect();
    let near = |o: &Obb| {
        super::yards::patches_of(&o.grow(45.0)).any(|p| patches.contains(&p)) || lines.iter().any(|(l, hw)| geom::dist_point_poly(o.c, l).0 < hw + o.half.length() + 2.0)
    };
    let drives = super::yards::Drives::new(&*pt.e, &pt.era, &pt.region, plan, &near);
    if !roads.is_empty() {
        let mut drops = drives.crossings(plan);
        for k in roads {
            draw_road(&mut pt, plan, &plan.roads[*k], std::mem::take(&mut drops[*k]));
        }
    }
    if !roads.is_empty() {
        draw_hydrants(&mut pt, plan);
    }
    if !patches.is_empty() {
        super::yards::draw_yards(&mut pt, plan, &drives, Some(patches));
    }
    pt.upload();
    pt.ids
}

/// The signs of a town alone (their names have changed).
pub fn draw_signs(e: &mut dyn Canvas, plan: &SettlementPlan, name: &str, body: String, left: usize) -> Vec<u32> {
    let mut pt = Painter::new(e, vec!["architect".into(), format!("settlement:{name}")], body, left, String::new(), String::new());
    super::signs::draw_signs(&mut pt, plan, name);
    pt.upload();
    pt.ids
}

fn draw_site(pt: &mut Painter, b: &super::settlement::Site) {
    if matches!(b.form.as_str(), "park" | "pitch" | "construction_site" | "rail_yard") {
        draw_open_site(pt, b);
        return;
    }
    let spec = seated_spec(pt.e, b);
    let (size, cy) = super::kit::building_box(&spec);
    let what = if b.landmark { "landmark" } else { "building" };
    let foot = foot_line(b, b.floor_y + cy - size.y * 0.5, &|x, z| pt.e.ground(x, z));
    let data = json!({"building": b.building, "label": b.label, "name": b.name, "site": b.id, "tier": b.tier, "floors": b.floors, "foot": foot, "kit": {"b": spec}});
    let pos = Vec3::new(b.obb.c.x, b.floor_y + cy, b.obb.c.y);
    let name = spec.key();
    let sp = spec.clone();
    pt.put_kit(what, name, move || super::kit::building_unit(&sp), pos, [b.angle_deg, 0.0, 0.0], size, b.color, true, data);
    if b.form == "marina" {
        draw_marina(pt, b);
    }
}

/// Pontoons out over the water in front of a marina office, with boats moored along them.
fn draw_marina(pt: &mut Painter, b: &super::settlement::Site) {
    let o = b.obb;
    let data = json!({"building": b.building, "site": b.id, "part": "pontoon"});
    let wl = pt.e.water_level();
    let yaw = b.angle_deg;
    let n = 3;
    for i in 0..n {
        let lx = (i as f32 - (n - 1) as f32 * 0.5) * (o.half.x * 2.0 / n as f32).max(8.0);
        let len = 36.0;
        // behind the building (the side away from the street), where marinas meet the water
        let q = o.to_world(Vec2::new(lx, o.half.y + 2.0 + len * 0.5));
        let y = pt.e.ground(q.x, q.y).max(wl) + 0.35;
        pt.put("pontoon", "cube", Vec3::new(q.x, y, q.y), [yaw, 0.0, 0.0], Vec3::new(2.4, 0.3, len), [0.55, 0.45, 0.35], 0.0, true, data.clone());
        for k in 0..3 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let bq = o.to_world(Vec2::new(lx + side * 3.4, o.half.y + 8.0 + k as f32 * 10.0));
            let by = pt.e.ground(bq.x, bq.y).max(wl) + 0.5;
            let hull = [[0.95, 0.95, 0.95], [0.2, 0.3, 0.55], [0.8, 0.2, 0.15]][(b.seed as usize + i + k) % 3];
            pt.put("boat", "cube", Vec3::new(bq.x, by, bq.y), [yaw, 0.0, 0.0], Vec3::new(2.6, 1.0, 8.0), hull, 0.0, false, data.clone());
            pt.put("boat", "cylinder", Vec3::new(bq.x, by + 5.0, bq.y), [0.0; 3], Vec3::new(0.15, 9.0, 0.15), [0.85, 0.85, 0.85], 0.0, false, data.clone());
        }
    }
}

/// Sites that are mostly open ground: parks, sports grounds, construction sites and rail yards.
fn draw_open_site(pt: &mut Painter, b: &super::settlement::Site) {
    let o = b.obb;
    let c = o.c;
    let (w, d) = (b.size[0], b.size[1]);
    let yaw = b.angle_deg;
    let data = json!({"building": b.building, "label": b.label, "site": b.id, "tier": b.tier, "floors": b.floors});
    let what = "building";
    let at = |lx: f32, lz: f32| o.to_world(Vec2::new(lx, lz));
    let g = |pt: &Painter, q: Vec2| pt.e.ground(q.x, q.y);
    let mut rng = geom::Rng::new(b.seed ^ 0x51DE);
    match b.form.as_str() {
        "park" => {
            draw_patch(pt, "park", c, Vec2::new(w, d), yaw, "grass");
            // paths across, a pond, trees round the edge and in clumps, benches by the paths
            draw_patch(pt, "path", c, Vec2::new(3.0, d * 0.95), yaw, "gravel");
            draw_patch(pt, "path", c, Vec2::new(w * 0.95, 3.0), yaw, "gravel");
            let pond = at(w * 0.22, d * 0.2);
            let pr = (w.min(d) * 0.14).max(6.0);
            pt.put("pond", "cylinder", Vec3::new(pond.x, g(pt, pond) + 0.06, pond.y), [0.0; 3], Vec3::new(pr * 2.0, 0.1, pr * 1.4), [0.12, 0.25, 0.32], 0.0, false, data.clone());
            let species = ["tree:oak", "tree:maple", "tree:beech", "tree:birch"];
            let n = ((w + d) / 9.0) as usize;
            for k in 0..n.min(60) {
                let t = k as f32 / n as f32 * 4.0;
                let (lx, lz) = match t as u32 {
                    0 => (-w * 0.5 + 3.0 + (w - 6.0) * t.fract(), -d * 0.5 + 3.0),
                    1 => (w * 0.5 - 3.0, -d * 0.5 + 3.0 + (d - 6.0) * t.fract()),
                    2 => (w * 0.5 - 3.0 - (w - 6.0) * t.fract(), d * 0.5 - 3.0),
                    _ => (-w * 0.5 + 3.0, d * 0.5 - 3.0 - (d - 6.0) * t.fract()),
                };
                let q = at(lx, lz);
                pt.put_tree(species[k % species.len()], Vec3::new(q.x, g(pt, q), q.y), 0.8 + rng.f() * 0.4, data.clone());
            }
            for k in 0..12 {
                let q = at((rng.f() - 0.5) * w * 0.7, (rng.f() - 0.5) * d * 0.7);
                if q.distance(pond) < pr + 3.0 || o.to_local(q).x.abs() < 4.0 || o.to_local(q).y.abs() < 4.0 {
                    continue;
                }
                pt.put_tree(species[(k + 1) % species.len()], Vec3::new(q.x, g(pt, q), q.y), 0.9 + rng.f() * 0.4, data.clone());
            }
            for k in 0..4 {
                let q = at(3.2, (k as f32 - 1.5) * d * 0.2);
                let spec = super::kit::PropSpec { kind: "bench".into(), era: pt.era.clone(), seed: 0 };
                pt.put_furniture(spec, Vec3::new(q.x, g(pt, q), q.y), yaw + 90.0, true);
            }
        }
        "pitch" => {
            draw_patch(pt, "pitch", c, Vec2::new(w, d), yaw, "grass");
            let line = [0.95, 0.95, 0.95];
            let (pw, pd) = (w * 0.8, d * 0.8);
            for (lx, lz, sw, sd) in [(0.0, -pd * 0.5, pw, 0.12), (0.0, pd * 0.5, pw, 0.12), (-pw * 0.5, 0.0, 0.12, pd), (pw * 0.5, 0.0, 0.12, pd), (0.0, 0.0, pw, 0.12)] {
                let q = at(lx, lz);
                pt.put("pitch_line", "cube", Vec3::new(q.x, g(pt, q) + 0.04, q.y), [yaw, 0.0, 0.0], Vec3::new(sw, 0.05, sd), line, 0.2, false, data.clone());
            }
            for s in [-1.0f32, 1.0] {
                let q = at(0.0, s * pd * 0.5);
                let y = g(pt, q);
                for side in [-1.0f32, 1.0] {
                    let p = at(side * 3.66, s * pd * 0.5);
                    pt.put("goal", "cylinder", Vec3::new(p.x, y + 1.22, p.y), [0.0; 3], Vec3::new(0.12, 2.44, 0.12), line, 0.0, false, data.clone());
                }
                pt.put("goal", "cube", Vec3::new(q.x, y + 2.44, q.y), [yaw, 0.0, 0.0], Vec3::new(7.32, 0.12, 0.12), line, 0.0, false, data.clone());
            }
            let st = at(pw * 0.5 + (w - pw) * 0.25, 0.0);
            let sy = g(pt, st);
            pt.put("stand", "cube", Vec3::new(st.x, sy + 1.5, st.y), [yaw, 0.0, 12.0], Vec3::new(((w - pw) * 0.4).max(3.0), 3.0, pd * 0.5), [0.55, 0.56, 0.6], 0.0, true, data.clone());
        }
        "construction_site" => {
            draw_patch(pt, "site", c, Vec2::new(w, d), yaw, "gravel");
            // hoarding round the lot, with a gate in the front
            let fence = [0.85, 0.85, 0.82];
            let hw = w * 0.5 - 0.5;
            let hd = d * 0.5 - 0.5;
            let corners = [Vec2::new(-hw, -hd), Vec2::new(hw, -hd), Vec2::new(hw, hd), Vec2::new(-hw, hd)];
            for k in 0..4 {
                let (a, bb) = (corners[k], corners[(k + 1) % 4]);
                let n = (a.distance(bb) / 12.0).ceil().max(1.0) as usize;
                for s in 0..n {
                    let la = a.lerp(bb, s as f32 / n as f32);
                    let lb = a.lerp(bb, (s + 1) as f32 / n as f32);
                    let mid = (la + lb) * 0.5;
                    if k == 0 && mid.x.abs() < 4.0 {
                        continue; // the gate
                    }
                    let q = o.to_world(mid);
                    let fy = g(pt, q);
                    pt.beam("fence", Vec3::new(o.to_world(la).x, fy + 2.0, o.to_world(la).y), Vec3::new(o.to_world(lb).x, fy + 2.0, o.to_world(lb).y), 0.1, 2.0, fence, true);
                }
            }
            // the frame going up: columns on a grid, slabs on the floors done so far, scaffolding on two faces
            let floors_done = ((b.floors as f32) * (0.3 + 0.5 * rng.f())).ceil().max(1.0) as u32;
            let fh = b.floor_height_m.max(3.0);
            let (fw, fd) = (w * 0.6, d * 0.55);
            let base = b.floor_y;
            let concrete = [0.7, 0.69, 0.66];
            let nx = (fw / 7.0).ceil().max(1.0) as i32;
            let nz = (fd / 7.0).ceil().max(1.0) as i32;
            for i in 0..=nx {
                for j in 0..=nz {
                    let q = at(-fw * 0.5 + fw * i as f32 / nx as f32, -fd * 0.5 + fd * j as f32 / nz as f32 + d * 0.05);
                    let h = floors_done as f32 * fh;
                    pt.put("frame", "cube", Vec3::new(q.x, base + h * 0.5, q.y), [yaw, 0.0, 0.0], Vec3::new(0.5, h, 0.5), concrete, 0.0, false, data.clone());
                }
            }
            let fc = at(0.0, d * 0.05);
            for f in 1..=floors_done {
                pt.put("frame", "cube", Vec3::new(fc.x, base + f as f32 * fh - 0.15, fc.y), [yaw, 0.0, 0.0], Vec3::new(fw + 0.5, 0.3, fd + 0.5), concrete, 0.0, true, data.clone());
            }
            let scaff = [0.55, 0.57, 0.6];
            let sh = floors_done as f32 * fh + 1.0;
            for (lz, rot) in [(-fd * 0.5 - 1.2 + d * 0.05, 0.0)] {
                let n = (fw / 2.5).ceil() as i32;
                for k in 0..=n {
                    let q = at(-fw * 0.5 + fw * k as f32 / n as f32, lz);
                    pt.put("scaffolding", "cylinder", Vec3::new(q.x, base + sh * 0.5, q.y), [rot, 0.0, 0.0], Vec3::new(0.06, sh, 0.06), scaff, 0.0, false, data.clone());
                }
                for f in 0..=floors_done {
                    let q = at(0.0, lz);
                    pt.put("scaffolding", "cube", Vec3::new(q.x, base + f as f32 * fh + 0.05, q.y), [yaw, 0.0, 0.0], Vec3::new(fw, 0.06, 1.0), [0.6, 0.48, 0.3], 0.0, false, data.clone());
                }
            }
            // a tower crane beside the frame
            let cq = at(fw * 0.5 + (w * 0.5 - fw * 0.5) * 0.5, -fd * 0.2);
            let cy = g(pt, cq);
            let mast = (floors_done as f32 * fh + 18.0).max(30.0);
            let yellow = [0.92, 0.72, 0.1];
            pt.put("crane", "cube", Vec3::new(cq.x, cy + mast * 0.5, cq.y), [yaw, 0.0, 0.0], Vec3::new(1.8, mast, 1.8), yellow, 0.0, true, data.clone());
            let jib_yaw = yaw + rng.f() * 360.0;
            let a = jib_yaw.to_radians();
            let dir = Vec2::new(a.sin(), a.cos());
            let jib = (w.max(d) * 0.8).max(30.0);
            let jc = cq + dir * (jib * 0.5 - 6.0);
            pt.put("crane", "cube", Vec3::new(jc.x, cy + mast + 0.8, jc.y), [jib_yaw, 0.0, 0.0], Vec3::new(1.4, 1.6, jib), yellow, 0.0, false, data.clone());
            let cc = cq - dir * 6.0;
            pt.put("crane", "cube", Vec3::new(cc.x, cy + mast - 0.5, cc.y), [jib_yaw, 0.0, 0.0], Vec3::new(3.0, 2.5, 4.0), [0.45, 0.45, 0.47], 0.0, false, data.clone());
            let cab = cq + dir * 1.8;
            pt.put("crane", "cube", Vec3::new(cab.x, cy + mast - 1.5, cab.y), [jib_yaw, 0.0, 0.0], Vec3::new(2.0, 2.2, 2.0), [0.9, 0.9, 0.9], 0.0, false, data.clone());
            let hook = cq + dir * (jib * 0.6);
            let drop = mast * 0.5;
            pt.put("crane", "cylinder", Vec3::new(hook.x, cy + mast - drop * 0.5, hook.y), [0.0; 3], Vec3::new(0.05, drop, 0.05), [0.2, 0.2, 0.2], 0.0, false, data.clone());
            // site cabins by the gate
            for k in 0..2 {
                let q = at(-w * 0.5 + 5.0, -d * 0.5 + 4.0 + k as f32 * 3.0);
                let y = g(pt, q);
                pt.put("cabin", "cube", Vec3::new(q.x, y + 1.3, q.y), [yaw + 90.0, 0.0, 0.0], Vec3::new(6.0, 2.6, 2.5), [0.25, 0.4, 0.65], 0.0, true, data.clone());
            }
        }
        "rail_yard" => {
            draw_patch(pt, "rail_yard", c, Vec2::new(w, d), yaw, "gravel");
            // tracks run along the long side
            let (long, across, along_x) = if w >= d { (w, d, true) } else { (d, w, false) };
            let tracks = ((across - 8.0) / 5.0).floor().clamp(2.0, 8.0) as i32;
            let year = if b.year > 0 { b.year } else { pt.year };
            let tech = super::epoch::tech_of(year);
            let car = if tech < 6.8 { 8.0 } else { 14.0 };
            // (models lie along z)
            let turn = yaw + if along_x { 90.0 } else { 0.0 };
            let place = |along: f32, off: f32| if along_x { at(along, off) } else { at(off, along) };
            // `length` metres of something standing on the ground, tipped as the ground falls
            let lay = |pt: &mut Painter, what: &str, along: f32, off: f32, size: [f32; 3], seed: u64, up: f32, collider: bool| {
                let item = super::sitekit::SiteItem { kind: what.into(), size, colors: vec![], text: String::new(), year, tech, region: pt.region.clone(), seed };
                let (name, c, scale) = pt.model(&item);
                let ends = [-0.5f32, 0.5].map(|k| { let q = place(along + k * size[2], off); Vec3::new(q.x, g(pt, q), q.y) });
                // which end is which: model z points along the turned axis
                let fwd = Quat::from_rotation_y(turn.to_radians()) * Vec3::Z;
                let d = (ends[1] - ends[0]) * (ends[1] - ends[0]).dot(fwd).signum();
                let pitch = -d.y.atan2(Vec2::new(d.x, d.z).length());
                let rot = Quat::from_euler(glam::EulerRot::YXZ, turn.to_radians(), pitch, 0.0);
                let foot = (ends[0] + ends[1]) * 0.5 + Vec3::Y * up;
                pt.put(what, &name, foot + rot * c, [turn, pitch.to_degrees(), 0.0], scale, [1.0; 3], 0.0, collider, json!({"building": b.building, "site": b.id, "object": what, "foot": c, "kit": {"o": item}}));
            };
            let pieces = (long * 0.95 / 14.0).ceil().max(1.0);
            let piece = long * 0.95 / pieces;
            for t in 0..tracks {
                let off = (t as f32 - (tracks - 1) as f32 * 0.5) * 5.0;
                for i in 0..pieces as i32 {
                    lay(pt, "track", (i as f32 + 0.5 - pieces * 0.5) * piece, off, [3.2, 0.35, piece], 0, 0.0, false);
                }
                // wagons on some tracks, coupled together
                let mut n = (rng.f() * (long / (car + 4.0)) * 0.7) as i32;
                let mut first = -long * 0.4;
                // every other train has its engine (models look along -z: it stands at the low end)
                if n >= 2 && (t as u64 ^ b.seed) & 1 == 0 {
                    let size = super::wheeled::engine_size(tech >= 6.8);
                    let head = -long * 0.47 + 1.0;
                    first = head + size[2] + 0.6 + car * 0.5;
                    n = n.min(((long * 0.47 - first) / (car + 0.6)) as i32);
                    lay(pt, "engine", head + size[2] * 0.5, off, size, (b.seed >> 1) ^ t as u64, 0.34, true);
                }
                for k in 0..n {
                    lay(pt, "wagon", first + k as f32 * (car + 0.6), off, [2.9, 4.0, car], (rng.f() * 36.0) as u64, 0.34, true);
                }
            }
            // a signal box beside them at one end
            let q = place(long * 0.44, across * 0.5 - 2.6);
            let y = g(pt, q);
            let spec = super::kit::KitSpec {
                form: "house".into(),
                category: "industrial".into(),
                building: "signal_box".into(),
                era: b.era.clone(),
                region: b.region.clone(),
                tier: "middle".into(),
                wall: "brick".into(),
                roof_mat: "slate".into(),
                roof: "hip".into(),
                w: 6.4,
                d: 4.4,
                floors: 2,
                floor_h: 2.9,
                roof_h: 1.4,
                plinth: 0.75,
                roof_color: b.roof_color,
                seed: b.seed % 8,
                ..Default::default()
            };
            let (size, cy) = super::kit::building_box(&spec);
            let sp = spec.clone();
            pt.put_kit(what, spec.key(), move || super::kit::building_unit(&sp), Vec3::new(q.x, y + 0.3 + cy, q.y), [if along_x { yaw } else { yaw + 90.0 }, 0.0, 0.0], size, b.color, true, json!({"building": b.building, "site": b.id, "part": "signal_box", "kit": {"b": spec}}));
        }
        _ => {}
    }
}

/// Rows use the plan stations, including the short final stretch and bends.
/// The crown fades away on the approach to a shared level junction.
struct Bed<'a> {
    road: &'a super::roads::Road,
    xz: Vec<Vec2>,
    dist: Vec<f32>,
    crown: Vec<f32>,
    bridges: Vec<(f32, f32)>,
    /// where the kerb is low for a drive (yards.rs)
    drops: Vec<super::yards::Crossing>,
    /// a street of an old town without kerbs, whose edges are worn
    worn: bool,
    /// the paved streets that an earth lane runs into: their lines and half widths
    paved: Vec<(Vec<Vec2>, f32)>,
}

impl<'a> Bed<'a> {
    fn new(r: &'a super::roads::Road) -> Self {
        let xz = r.xz();
        let dist = super::grading::stations(&xz);
        let mut crown: Vec<f32> = r.junction.iter().map(|&flat| if flat { 0.0 } else { 1.0 }).collect();
        for i in 1..dist.len() {
            crown[i] = crown[i].min(crown[i - 1] + (dist[i] - dist[i - 1]) / 12.0);
        }
        for i in (1..dist.len()).rev() {
            crown[i - 1] = crown[i - 1].min(crown[i] + (dist[i] - dist[i - 1]) / 12.0);
        }
        let bridges = r.structures.iter().filter(|st| st.kind == "bridge").map(|st| (st.from_m - 2.0, st.to_m + 2.0)).collect();
        let worn = r.lanes == 0 && r.drawn_sidewalk() == 0.0 && matches!(r.surface.as_str(), "cobbles" | "setts" | "earth" | "dirt" | "gravel");
        Self { road: r, xz, dist, crown, bridges, drops: vec![], worn, paved: vec![] }
    }

    /// An earth lane ends under the stones of a street it meets, not in a wedge on top of them.
    fn under_streets(mut self, plan: &SettlementPlan) -> Self {
        let earth = |s: &str| matches!(s, "earth" | "dirt" | "gravel");
        if self.worn && earth(&self.road.surface) {
            let near = |l: &[Vec2], hw: f32| self.xz.iter().any(|p| geom::dist_point_poly(*p, l).0 < hw) || l.windows(2).any(|w| self.xz.windows(2).any(|v| geom::seg_intersect(w[0], w[1], v[0], v[1]).is_some()));
            self.paved = plan.roads.iter().filter(|r| r.id != self.road.id && !earth(&r.surface)).map(|r| (r.xz(), r.width_m * 0.5)).filter(|(l, hw)| near(l, *hw)).collect();
        }
        self
    }

    /// How deep it lies there.
    fn sunk(&self, p: Vec2) -> f32 {
        self.paved.iter().map(|(l, hw)| 1.0 - ((geom::dist_point_poly(p, l).0 - hw + 0.3) / 1.5).clamp(0.0, 1.0)).fold(0.0, f32::max) * 0.09
    }

    /// Low kerbs at these drives: not in the returns of a corner, and not on a bridge.
    fn with_drops(mut self, drops: Vec<super::yards::Crossing>) -> Self {
        let end = *self.dist.last().unwrap_or(&0.0);
        self.drops = drops
            .into_iter()
            .filter(|c| {
                let reach = c.half + KERB_RAMP;
                let n = (reach * 2.0).ceil() as i32;
                c.s > reach && c.s < end - reach && (-n..=n).map(|i| c.s + reach * i as f32 / n as f32).all(|s| {
                    let e = self.edge(s, c.side);
                    !e.open && e.out == 0.0 && e.turn == 0.0 && self.road.shape(s, end).turn == 0.0 && !self.on_bridge(s)
                })
            })
            .collect();
        self
    }

    /// How high the kerb stands here, as a share of its full height.
    fn kerb(&self, s: f32, side: f32) -> f32 {
        let up = |c: &super::yards::Crossing| ((s - c.s).abs() - c.half) / KERB_RAMP;
        self.drops.iter().filter(|c| c.side == side).map(up).fold(1.0, f32::min).clamp(KERB_LOW, 1.0)
    }

    fn on_bridge(&self, s: f32) -> bool {
        self.bridges.iter().any(|&(a, b)| s >= a && s <= b)
    }

    fn side(&self, i: usize) -> Vec2 {
        let last = self.xz.len() - 1;
        let through = if i == 0 { self.road.through[0] } else if i == last { self.road.through[1] } else { None };
        let tan = through.map_or_else(|| (self.xz[(i + 1).min(last)] - self.xz[i.saturating_sub(1)]).normalize_or(Vec2::X), Vec2::from);
        Vec2::new(-tan.y, tan.x)
    }

    // A kerb return adds rows between the planner's stations. Interpolate
    // the same profile and normals used by the pavement and bridge edges.
    fn sample(&self, s: f32) -> Section {
        let j = self.dist.partition_point(|&d| d < s).min(self.dist.len() - 1);
        let i = j.saturating_sub(1);
        let t = ((s - self.dist[i]) / (self.dist[j] - self.dist[i]).max(1e-6)).clamp(0.0, 1.0);
        let y = self.road.points[i][1];
        Section {
            p: self.xz[i].lerp(self.xz[j], t),
            side: self.side(i).lerp(self.side(j), t).normalize_or(self.side(i)),
            y: y + (self.road.points[j][1] - y) * t,
            crown: self.crown[i] + (self.crown[j] - self.crown[i]) * t,
        }
    }

    fn rows(&self) -> Vec<f32> {
        let mut rows = self.dist.clone();
        for m in &self.road.mouths {
            m.samples(&mut rows);
        }
        for c in &self.drops {
            rows.extend([c.half, c.half + KERB_RAMP].iter().flat_map(|r| [c.s - r, c.s + r]));
        }
        self.road.shape_samples(*self.dist.last().unwrap(), &mut rows);
        if self.worn {
            // (as close as its edge winds)
            let n = (self.dist.last().unwrap() / 1.6) as usize;
            rows.extend((1..n).map(|i| i as f32 * 1.6));
        }
        rows.retain(|s| *s >= 0.0 && *s <= *self.dist.last().unwrap());
        rows.sort_unstable_by(f32::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        rows
    }

    /// How far the edge of a street without kerbs lies out of line: feet and wheels wear it away here, grass and earth
    /// creep over it there.
    fn ragged(&self, s: f32, side: f32) -> f32 {
        if !self.worn {
            return 0.0;
        }
        let ends = (s.min(self.dist.last().unwrap() - s) / 4.0 - 0.5).clamp(0.0, 1.0);
        let n = |l: f32, k: u32| {
            let (i, f) = ((s / l).floor(), (s / l).fract());
            let h = |i: f32| crate::noise::hashf(i as i32 + if side > 0.0 { 4096 } else { 0 }, self.road.id as i32, k) * 2.0 - 1.0;
            h(i) + (h(i + 1.0) - h(i)) * f * f * (3.0 - 2.0 * f)
        };
        ends * (0.22 * n(6.5, 71) + 0.14 * n(1.9, 72))
    }

    fn edge(&self, s: f32, side: f32) -> Edge {
        self.road.mouths.iter().filter(|m| m.side == side).filter_map(|m| m.edge(s))
            .max_by(|a, b| a.open.cmp(&b.open).then(a.out.total_cmp(&b.out))).unwrap_or_default()
    }
}

struct Section {
    p: Vec2,
    side: Vec2,
    y: f32,
    crown: f32,
}

impl Section {
    fn top(&self, o: f32) -> f32 {
        self.y - 0.02 * self.crown * o.abs()
    }
}

// Leave pavement thickness and a shoulder beyond the mesh so nearby
// terrain triangles can interpolate across the edge without clipping it.
const PAVEMENT: f32 = 0.12;
/// The step up from the carriageway to the pavement.
const KERB: f32 = 0.15;
/// What is left of that step at a drive, as a share of it, and how far the kerb takes to come down to it.
const KERB_LOW: f32 = 0.15;
const KERB_RAMP: f32 = 0.9;
const SHOULDER: f32 = 2.5;

/// Run per rise of a road's embankment (1:2, a bank that grass and a mower can hold).
const BANK_RUN: f32 = 2.0;
/// Widest an embankment gets before the road is held up by a retaining wall instead.
const BANK_MAX_M: f32 = 12.0;
/// How far out the foot of a retaining wall stands from the road edge (kit::road draws a verge this steep as a wall).
pub(crate) const WALL_FOOT_M: f32 = 0.35;

/// How far out from the road edge `e` (going `dir`) the embankment under a road whose edge is at height `top`
/// meets the ground (0.3 m below it, so it is not lost under the drawn terrain), at most 1 in `BANK_RUN`; at least
/// `min`. Where no such bank fits within `BANK_MAX_M` the answer is `WALL_FOOT_M`: a retaining wall.
fn bank_reach(ground: &dyn Fn(f32, f32) -> f32, e: Vec2, dir: Vec2, top: f32, min: f32) -> f32 {
    let drop_at = |d: f32| {
        let q = e + dir * d;
        top - (ground(q.x, q.y) - 0.3)
    };
    // first guess from the fill at the edge, then out a metre at a time (the ground may fall away further)
    let mut d = min.max(drop_at(0.0) * BANK_RUN).min(BANK_MAX_M);
    loop {
        if drop_at(d) <= d / BANK_RUN {
            return d;
        }
        if d >= BANK_MAX_M {
            return WALL_FOOT_M.min(min);
        }
        d = (d + 1.0).min(BANK_MAX_M);
    }
}

/// The level ground each building stands on: discs along its footprint, all at the pad's level, easing into the
/// slope around. Laid before the roads, so a street always wins where the two meet.
pub fn pad_edits(plan: &SettlementPlan, body: &str) -> Vec<StampDef> {
    let mut edits = vec![];
    for b in &plan.buildings {
        // (blocks and shops stand in the slope: terraces.rs `held`)
        let Some(level) = b.pad.filter(|_| b.land[0].is_empty()) else { continue };
        let depth = (b.ground_max - level).abs().max((level - b.ground_min).abs());
        edits.extend(footprint_edits(&b.obb, level, 0.0, (1.5 + 1.6 * depth).clamp(2.0, 7.0), body));
    }
    // (the discs reach under the walls next door: that ground is put back)
    edits.extend(super::terraces::pads(plan).iter().map(|p| p.stamp(body)));
    edits
}

/// The level ground for one building by itself, cut into the slope as deep as it is filled out below, and the highest
/// point of the land under it now.
pub fn building_pad(g: &dyn Ground, o: &Obb) -> (super::sites::Pad, f32) {
    let (nx, nz) = ((o.half.x * 2.0 / 3.0).ceil().clamp(2.0, 60.0) as i32, (o.half.y * 2.0 / 3.0).ceil().clamp(2.0, 60.0) as i32);
    let at = |i: i32, n: i32, half: f32| (i as f32 / n as f32 * 2.0 - 1.0) * half;
    let land: Vec<f32> = (0..=nx).flat_map(|i| (0..=nz).map(move |j| (i, j))).map(|(i, j)| o.to_world(Vec2::new(at(i, nx, o.half.x), at(j, nz, o.half.y)))).map(|p| g.height(p.x, p.y)).collect();
    let (lo, hi) = land.iter().fold((f32::MAX, f32::MIN), |(lo, hi), h| (lo.min(*h), hi.max(*h)));
    let mut level = land.iter().sum::<f32>() / land.len() as f32;
    if lo < g.water_level() {
        level = level.max(g.water_level() + 0.5);
    }
    let depth = (hi - level).max(level - lo);
    // a path's width beyond the walls
    let (half, long) = (o.half.x + 1.5, o.half.y + 1.5);
    let (a, b) = (o.to_world(Vec2::new(0.0, -long)), o.to_world(Vec2::new(0.0, long)));
    (super::sites::Pad { a: a.into(), b: b.into(), half, ya: level, yb: level, ease: (1.5 + 1.6 * depth).clamp(2.0, 14.0), bare: true }, hi)
}

/// The discs that cover a building's footprint: a level pad (`kind` 0), or no more than cleared of plants (2).
pub fn footprint_edits(o: &Obb, level: f32, kind: f32, falloff: f32, body: &str) -> Vec<StampDef> {
    let (hx, hz) = (o.half.x, o.half.y);
    let (long, short, axis) = if hx > hz { (hx, hz, Vec2::X) } else { (hz, hx, Vec2::Y) };
    let n = (long / short.max(1.0)).ceil().clamp(1.0, 12.0) as usize;
    let half = long / n as f32;
    // reaches the corners of its share of the footprint, and a path's width beyond the walls
    let radius = half.hypot(short) + 0.6;
    (0..n)
        .map(|i| {
            let p = o.to_world(axis * (half * (2 * i + 1) as f32 - long));
            StampDef { x: p.x, z: p.y, radius, height: level, kind, falloff, body: body.into(), road_end: None }
        })
        .collect()
}

/// Runways and aprons: an even strip each, cut and filled, with nothing growing on it. The runway runs straight from
/// the land at one end to the land at the other, and the apron lies in its plane.
pub fn airfield_edits(plan: &SettlementPlan, body: &str, ground: &dyn Ground) -> Vec<StampDef> {
    // the ends of a strip, its margin included
    let ends = |f: &Feature, margin: f32| {
        let (c, a) = (Vec2::new(f.pos[0], f.pos[2]), f.yaw_deg.to_radians());
        let half = Vec2::new(a.sin(), a.cos()) * (f.size[2] * 0.5 + margin);
        (c - half, c + half)
    };
    let mut edits = vec![];
    let mut first = None;
    for f in &plan.features {
        let margin = match f.kind.as_str() {
            "runway" => 12.0,
            "apron" => 3.0,
            _ => continue,
        };
        let (a, b) = ends(f, margin);
        let own = (a, b, ground.height(a.x, a.y), ground.height(b.x, b.y));
        let (o, e, h0, h1) = if f.kind == "runway" { first.get_or_insert(own); own } else { first.unwrap_or(own) };
        let level = |p: Vec2| h0 + (h1 - h0) * (p - o).dot(e - o) / (e - o).length_squared().max(1.0);
        // the banks are as long as the deepest cut or fill asks for
        let depth = (0..=24).map(|i| a.lerp(b, i as f32 / 24.0)).map(|p| (ground.height(p.x, p.y) - level(p)).abs()).fold(0.0, f32::max);
        edits.push(StampDef { x: a.x, z: a.y, radius: f.size[0] * 0.5 + margin, height: level(a), kind: 5.0, falloff: (10.0 + 4.0 * depth).min(60.0), body: body.into(), road_end: Some([b.x, level(b), b.y]) });
    }
    edits
}

pub fn road_edits(roads: &[super::roads::Road], body: &str, ground: &dyn Ground) -> Vec<StampDef> {
    let mut edits = vec![];
    for r in roads {
        let bed = Bed::new(r);
        let mut i = 0;
        while i + 1 < r.points.len() {
            if bed.on_bridge((bed.dist[i] + bed.dist[i + 1]) * 0.5) || bed.on_bridge(bed.dist[i]) || bed.on_bridge(bed.dist[i + 1]) {
                i += 1;
                continue;
            }
            // Coalesce short straight runs where the chord stays within
            // 2 cm vertically and 10 cm horizontally of every station.
            let mut j = i + 1;
            while j + 1 < r.points.len() && j - i < 4 && !bed.on_bridge(bed.dist[j + 1]) {
                let end = j + 1;
                if !(i + 1..end).all(|k| {
                    let (d, t) = geom::dist_point_seg(bed.xz[k], bed.xz[i], bed.xz[end]);
                    d < 0.1 && (r.points[i][1] + t * (r.points[end][1] - r.points[i][1]) - r.points[k][1]).abs() < 0.02
                }) {
                    break;
                }
                j = end;
            }
            let [x, y, z] = r.points[i];
            let [ex, ey, ez] = r.points[j];
            let mid = (bed.xz[i] + bed.xz[j]) * 0.5;
            let side = bed.side(i.midpoint(j)) * (r.width_m * 0.5 + SHOULDER);
            let mut depth = (i..=j).map(|k| (r.points[k][1] - r.ground[k]).abs()).fold(0.0, f32::max);
            for q in [mid + side, mid - side] {
                depth = depth.max(((y + ey) * 0.5 - ground.height(q.x, q.y)).abs());
            }
            edits.push(StampDef {
                x,
                z,
                height: y - PAVEMENT,
                kind: 3.0,
                body: body.into(),
                radius: r.width_m * 0.5 + SHOULDER,
                falloff: (6.0 + 2.5 * depth).min(48.0),
                road_end: Some([ex, ey - PAVEMENT, ez]),
            });
            i = j;
        }
        // the ground under a turning place
        for (c, radius) in r.heads() {
            let y = bed.sample(geom::dist_point_poly(c, &bed.xz).1).y - PAVEMENT;
            let reach = radius + r.drawn_sidewalk() + SHOULDER;
            let depth = [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y].iter().map(|d| c + *d * reach).map(|q| (y - ground.height(q.x, q.y)).abs()).fold(0.0, f32::max);
            edits.push(StampDef { x: c.x, z: c.y, height: y, kind: 3.0, body: body.into(), radius: reach, falloff: (6.0 + 2.5 * depth).min(48.0), road_end: Some([c.x + 0.2, y, c.y]) });
        }
    }
    edits
}

/// Two roads that go on from each other in a bend share their last cross-section: no wedge stays open between them. The
/// kerbs run on, within a plan and between two.
#[test]
fn a_road_that_goes_on_as_another_leaves_no_gap() {
    use super::{grading, roads::Router, rules::RuleSet, terrain::Flat};
    let g = Flat { h: 60.0, water: 0.0 };
    let rs = RuleSet::default();
    let router = Router { g: &g, rs: &rs, seed: 1 };
    for deg in [1.0f32, 8.0, 24.0] {
        let turn = Vec2::from_angle(deg.to_radians());
        for (two_plans, back) in [(false, false), (true, false), (true, true)] {
            let mut a = router.build_line(0, "street", &[Vec2::new(-80.0, 0.0), Vec2::ZERO], "test").unwrap();
            let line = if back { [turn * 80.0, Vec2::ZERO] } else { [Vec2::ZERO, turn * 80.0] };
            let mut b = router.build_line(1, "street", &line, "test").unwrap();
            if two_plans {
                assert_eq!(grading::seams(&mut [&mut a, &mut b], &[0, 1], |_| false), [true, true]);
                assert_eq!(grading::seams(&mut [&mut a, &mut b], &[0, 1], |_| false), [false, false], "once is enough");
            } else {
                grading::join(&mut [&mut a, &mut b]);
            }
            assert!(a.mouths.is_empty() && b.mouths.is_empty(), "{deg}: no corner, no opening");
            let offs = super::kit::road_offsets(a.width_m, a.drawn_sidewalk());
            let row = |r: &super::roads::Road, end: bool| {
                let bd = Bed::new(r);
                road_row(&bd, if end { bd.dist[bd.dist.len() - 1] } else { 0.0 }, &offs, &|_, _| 59.0)
            };
            let (ends, mut starts) = (row(&a, true), row(&b, back));
            if back {
                starts.reverse();
            }
            for (p, q) in ends.iter().zip(&starts) {
                assert!(p.distance(*q) < 0.02, "{deg} {two_plans} {back}: {p} and {q}");
            }
        }
    }
}

#[test]
fn road_shoulder_supports_both_edges_over_cuts_and_fills() {
    use super::{roads::Router, rules::RuleSet};
    use crate::procgen::{Stamp, WPos, apply_stamps};
    use crate::stamp_grid::Stamps;
    let g = super::terrain::Flat { h: 75.0, water: 0.0 };
    let rs = RuleSet::default();
    let router = Router { g: &g, rs: &rs, seed: 1 };
    let mut r = router.build(0, "street", &[Vec2::ZERO, Vec2::new(120.0, 0.0)], "test").unwrap();
    for p in &mut r.points {
        p[1] += p[0] * 0.05 - 3.0;
    }
    let bed = Bed::new(&r);
    let edits = road_edits(std::slice::from_ref(&r), "Terra", &g);
    assert!(edits.len() < r.points.len() / 2);
    let pos = |x: f32, z: f32| WPos::from_d(glam::DVec3::new(x as f64, 320000.0, z as f64));
    let stamps = Stamps::new(
        edits
            .iter()
            .map(|e| {
                let [x, y, z] = e.road_end.unwrap();
                Stamp {
                    center: pos(e.x, e.z),
                    radius: e.radius,
                    height: e.height,
                    kind: e.kind,
                    falloff: e.falloff,
                    road: Some([x - e.x, 0.0, z - e.z, y - e.height]),
                }
            })
            .collect(),
    );
    for (i, p) in r.points.iter().enumerate() {
        for o in [-0.5 * r.width_m, 0.0, 0.5 * r.width_m] {
            let top = bed.sample(bed.dist[i]).top(o);
            assert!((p[1] - top - 0.02 * o.abs()).abs() < 1e-5);
            let ground = apply_stamps(pos(p[0], o), 75.0 + o, &stamps);
            assert!((top - ground - PAVEMENT).abs() < 1e-4);
        }
        assert_eq!(apply_stamps(pos(p[0], 40.0), 80.0, &stamps), 80.0);
    }
}

/// One cross-section in site coordinates. Collapse the outside columns exactly
/// onto the asphalt edge in an opening, so the kit can omit whole strips there.
fn road_row(bd: &Bed, s: f32, offs: &[f32], ground: &dyn Fn(f32, f32) -> f32) -> Vec<Vec3> {
    let section = bd.sample(s);
    let (p, side) = (section.p, section.side);
    let tan = -side.perp();
    let hw = bd.road.width_m * 0.5;
    let plain = bd.road.inner();
    let shape = bd.road.shape(s, *bd.dist.last().unwrap());
    let (inner, sidewalk) = (shape.inner, shape.walk);
    // the pavement's columns keep their places on it
    let wide = sidewalk / bd.road.drawn_sidewalk().max(0.01);
    let edges = [bd.edge(s, -1.0), bd.edge(s, 1.0)];
    let deck = bd.on_bridge(s);
    let kerbs = [bd.kerb(s, -1.0), bd.kerb(s, 1.0)];
    offs.iter().map(|&o| {
        let sign = o.signum();
        let e = edges[usize::from(o > 0.0)];
        let normal = side * sign;
        let outside = o.abs() >= plain - 0.001;
        // (the kerb's own bend, or that of a corner)
        let (turn, bent) = if e.turn != 0.0 { (e.turn, e.radius) } else { (shape.turn, shape.radius) };
        let kerb = if outside {
            let rag = if e.open || e.out != 0.0 || e.turn != 0.0 || deck { 0.0 } else { bd.ragged(s, sign) };
            p + normal * (inner + e.out + rag) + tan * e.along
        } else {
            p + side * (o * inner / plain)
        };
        let dir = normal * turn.cos() + tan * turn.sin();
        // Keep the back of a tight return and its bank inside the arc.
        // Beyond the centre of the circle consecutive rows would fold over.
        // (up to it, or a hole is left in the pavement round it)
        let limit = if bent > 0.0 { bent } else { f32::INFINITY };
        let walk = if outside && !e.open { ((o.abs() - plain) * wide).clamp(0.0, sidewalk.min(limit * 0.995)) } else { 0.0 };
        let mut q = kerb + dir * walk;
        let offset = if outside { (inner + walk) * sign } else { o * inner / plain };
        let mut y = section.top(offset) + if walk > 0.01 {
            // at a drive the slabs rise from the low kerb to their full height at the back of the pavement
            let low = kerbs[usize::from(o > 0.0)];
            KERB * (low + (1.0 - low) * ((walk - 0.15 * wide) / (sidewalk - 0.15 * wide).max(0.1)).clamp(0.0, 1.0))
        } else {
            0.0
        };
        if o.abs() > hw + 0.01 && !deck && !e.open {
            let fill = y - ground(q.x, q.y);
            // (a street without kerbs has no verge of its own where it lies level with the land: its edge goes straight
            // into the ground, and what grows there grows up to it)
            let run = if bd.worn && fill < 0.35 { ((fill.max(0.0) + 0.25) * 1.8).max(0.45) } else { bank_reach(ground, q, dir, y, o.abs() - hw) };
            q += dir * run.min(limit - walk);
            y = ground(q.x, q.y).min(y) - 0.25;
        }
        if !bd.paved.is_empty() {
            y -= bd.sunk(q);
        }
        Vec3::new(q.x, y, q.y)
    }).collect()
}

/// `drops`: where drives cross its pavements.
fn draw_road(pt: &mut Painter, plan: &SettlementPlan, r: &super::roads::Road, drops: Vec<super::yards::Crossing>) {
    use super::kit;
    let bd = Bed::new(r).with_drops(drops).under_streets(plan);
    if bd.xz.len() < 2 || *bd.dist.last().unwrap() < 1.0 { return; }
    let hw = r.width_m * 0.5;
    let sidewalk = r.drawn_sidewalk();
    let offs = kit::road_offsets(r.width_m, sidewalk);
    let stations = bd.rows();
    let n = stations.len() - 1;
    let mut i0 = 0;
    while i0 < n {
        let i1 = (stations.partition_point(|&s| s <= stations[i0] + 160.0) - 1).max(i0 + 1);
        let start = bd.sample(stations[i0]);
        let origin = Vec3::new(start.p.x, start.y, start.p.y);
        let to_local = pt.local_frame(origin);
        let mut dist = stations[i0..=i1].to_vec();
        let bridge_rows: Vec<bool> = dist.iter().map(|&s| bd.on_bridge(s)).collect();
        let mut rows: Vec<Vec<[f32; 3]>> = {
            use rayon::prelude::*;
            let ground = pt.e.ground_fn();
            dist.par_iter().map(|&s| road_row(&bd, s, &offs, &ground).into_iter().map(|v| to_local(v).to_array()).collect()).collect()
        };
        // Close the exposed pavement at dead ends. These vertical faces
        // have zero plan area, so they add no slope to vehicle contacts.
        for end in [0, r.points.len() - 1] {
            if (end == 0 && i0 == 0 || end != 0 && i1 == n) && !r.junction[end] && !bd.on_bridge(bd.dist[end]) {
                let mut cap = if end == 0 { rows[0].clone() } else { rows.last().unwrap().clone() };
                for v in &mut cap { v[1] -= 0.6; }
                let index = if end == 0 { 0 } else { rows.len() };
                rows.insert(index, cap);
                dist.insert(index, bd.dist[end]);
            }
        }
        let shaped = r.finish != [None; 2];
        let shape: Vec<(f32, u32)> = dist.iter().filter(|_| shaped).map(|&s| r.shape(s, *bd.dist.last().unwrap())).map(|x| (x.inner, x.lanes)).collect();
        let spec = kit::RoadSpec { shape, surface: r.surface.clone(), width: r.width_m, lanes: r.lanes, sidewalk, shoulder: 0.0, origin: [0.0; 3], rows, offsets: offs.clone(), dist, seed: r.id as u64 };
        let name = format!("arch:r{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
        let region = pt.region.clone();
        let data = json!({"road": r.label, "class": r.class, "surface": r.surface, "kit": {"r": spec, "region": region}});
        let sp = spec.clone();
        let rg = region.clone();
        pt.put_kit("road", name, move || kit::road(&sp, &rg), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
        // the bridge's structure: deck edges, parapets, soffit and piers, from the kit
        if bridge_rows.iter().any(|b| *b) {
            let old = matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
            let mut spans = vec![];
            let mut cur: (Vec<[[f32; 3]; 2]>, Vec<f32>) = (vec![], vec![]);
            for i in i0..=i1 {
                if !bridge_rows[i - i0] {
                    if cur.0.len() >= 2 {
                        spans.push(std::mem::take(&mut cur));
                    }
                    cur = (vec![], vec![]);
                    continue;
                }
                let section = bd.sample(stations[i]);
                let (p, side) = (section.p, section.side);
                let deck = section.top(hw);
                let (l, rr) = (p - side * hw, p + side * hw);
                let g = pt.e.ground(p.x, p.y);
                cur.0.push([to_local(Vec3::new(l.x, deck, l.y)).to_array(), to_local(Vec3::new(rr.x, deck, rr.y)).to_array()]);
                cur.1.push(to_local(Vec3::new(p.x, g, p.y)).y);
            }
            if cur.0.len() >= 2 {
                spans.push(cur);
            }
            for (edges, ground) in spans {
                let spec = kit::BridgeSpec { kind: if old { "stone".into() } else { "concrete".into() }, edges, ground, seed: r.id as u64, ..Default::default() };
                let name = format!("arch:g{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
                let data = json!({"road": r.label, "kind": "bridge", "kit": {"g": spec}});
                let sp = spec.clone();
                pt.put_kit("bridge", name, move || kit::bridge(&sp), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
            }
        }
        i0 = i1;
    }
}

/// A paved rectangle (square, yard, car park) draped on the ground.
fn draw_patch(pt: &mut Painter, what: &str, c: Vec2, size: Vec2, angle_deg: f32, surface: &str) {
    draw_patch_ex(pt, what, c, size, angle_deg, surface, 1.5, 2.0);
}

/// What the paved squares of a place are laid with: as its streets, but never asphalt.
pub(super) fn square_surface(plan: &SettlementPlan) -> &str {
    plan.roads.iter().find(|r| r.class != "path" && r.class != "lane").map(|r| r.surface.as_str()).filter(|s| *s != "asphalt").unwrap_or("flags")
}

/// The level of paving at a point: above the highest ground within `reach` metres.
pub(super) fn paving_level(ground: &dyn Fn(f32, f32) -> f32, q: Vec2, reach: f32) -> f32 {
    if reach <= 0.0 {
        return ground(q.x, q.y) + 0.12;
    }
    let round = [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y, Vec2::new(0.7, 0.7), Vec2::new(-0.7, 0.7), Vec2::new(0.7, -0.7), Vec2::new(-0.7, -0.7)];
    round.iter().map(|d| q + *d * reach).fold(ground(q.x, q.y), |g, r| g.max(ground(r.x, r.y))) + 0.08
}

/// The ground of a paved place alone: beyond its edges the ground at the edge goes on, so that its paving is not lifted
/// to the next lot where that lies higher (terraces.rs).
fn own_ground<'a>(ground: &'a (dyn Fn(f32, f32) -> f32 + Sync), c: Vec2, [ax, az]: [Vec2; 2], size: Vec2) -> impl Fn(f32, f32) -> f32 + Sync + 'a {
    move |x, z| {
        let o = Vec2::new(x, z) - c;
        let q = c + ax * o.dot(ax).clamp(-size.x * 0.5, size.x * 0.5) + az * o.dot(az).clamp(-size.y * 0.5, size.y * 0.5);
        ground(q.x, q.y)
    }
}

/// The points of a sheet that `draw_patch_ex` lays, without its rim.
pub(super) fn sheet_rows(ground: &(dyn Fn(f32, f32) -> f32 + Sync), c: Vec2, size: Vec2, angle_deg: f32, reach: f32, cell: f32) -> Vec<Vec<Vec3>> {
    use rayon::prelude::*;
    let a = angle_deg.to_radians();
    let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
    let ground = &own_ground(ground, c, [ax, az], size);
    let [nx, nz] = [size.x, size.y].map(|s| (s / cell).ceil().max(1.0) as usize);
    let at = |i: usize, j: usize| {
        let q = c + ax * (size.x * (i as f32 / nx as f32 - 0.5)) + az * (size.y * (j as f32 / nz as f32 - 0.5));
        Vec3::new(q.x, paving_level(ground, q, reach), q.y)
    };
    (0..=nz).into_par_iter().map(|j| (0..=nx).map(|i| at(i, j)).collect()).collect()
}

/// `reach`: the surface stays above the highest ground within this many metres (0 = follow the ground);
/// `cell`: grid spacing.
#[allow(clippy::too_many_arguments)]
fn draw_patch_ex(pt: &mut Painter, what: &str, c: Vec2, size: Vec2, angle_deg: f32, surface: &str, reach: f32, cell: f32) {
    use super::kit;
    let a = angle_deg.to_radians();
    let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
    let origin = Vec3::new(c.x, pt.e.ground(c.x, c.y), c.y);
    let to_local = pt.local_frame(origin);
    let nx = (size.x / cell).ceil().max(1.0) as usize;
    let nz = (size.y / cell).ceil().max(1.0) as usize;
    // (sand and earth run out in a long low foot: a short one stood round a square as a dark step)
    let skirt = match surface {
        "cobbles" | "setts" => 0.45,
        "earth" => 1.6,
        _ => 0.6,
    };
    // a grid over the patch plus a skirt all round that runs down under the grass
    let mut offs: Vec<f32> = vec![-size.x * 0.5 - skirt];
    offs.extend((0..=nx).map(|i| -size.x * 0.5 + size.x * i as f32 / nx as f32));
    offs.push(size.x * 0.5 + skirt);
    let mut zs: Vec<f32> = vec![-size.y * 0.5 - skirt];
    zs.extend((0..=nz).map(|j| -size.y * 0.5 + size.y * j as f32 / nz as f32));
    zs.push(size.y * 0.5 + skirt);
    let ground = pt.e.ground_fn();
    let own = own_ground(&*ground, c, [ax, az], size);
    // The soil of a field sinks into the ground over its last few metres, here sooner and there later: it ends in bays and
    // tongues where the wild margin grows in, not along a ruler. (A paddy has its bund.)
    let ragged = surface.starts_with("crop:") && surface != "crop:5" && size.min_element() > 12.0;
    // The stones of a square dip a little at its edge, into the land or under the street that lies along it.
    let dips = what == "square" && matches!(surface, "cobbles" | "setts" | "earth" | "dirt" | "gravel");
    let sink = |i: usize, j: usize| {
        let h = (fxhash(&format!("{:.1}{:.1}/{i}/{j}", c.x, c.y)) % 1000) as f32 / 1000.0;
        match i.min(offs.len() - 1 - i).min(j).min(zs.len() - 1 - j) {
            1 => 0.16 + 0.22 * h,
            2 => 0.17 * h * h,
            _ => 0.0,
        }
    };
    use rayon::prelude::*;
    let rows: Vec<Vec<[f32; 3]>> = zs.par_iter().enumerate().map(|(j, &lz)| {
        offs.iter().enumerate().map(|(i, &lx)| {
            let q = c + ax * lx + az * lz;
            let rim = j == 0 || j + 1 == zs.len() || i == 0 || i + 1 == offs.len();
            let y = if rim { ground(q.x, q.y) - 0.3 } else { paving_level(&own, q, reach) - if ragged { sink(i, j) } else if dips && i.min(offs.len() - 1 - i).min(j).min(zs.len() - 1 - j) == 1 { 0.1 } else { 0.0 } };
            to_local(Vec3::new(q.x, y, q.y)).to_array()
        }).collect()
    }).collect();
    drop(own);
    drop(ground);
    let dist = zs.iter().map(|lz| lz + size.y * 0.5).collect();
    // a patch is a "road" with no verges or markings: width covers every column
    let spec = kit::RoadSpec { shape: vec![], surface: surface.to_string(), width: size.x + 10.0, lanes: 0, sidewalk: 0.0, shoulder: 0.0, origin: [0.0; 3], rows, offsets: offs, dist, seed: fxhash(&format!("{:.1}{:.1}", c.x, c.y)) };
    let name = format!("arch:p{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
    let region = pt.region.clone();
    let data = json!({"kind": what, "kit": {"r": spec, "region": region}});
    let sp = spec.clone();
    let rg = region.clone();
    pt.put_kit(what, name, move || kit::road(&sp, &rg), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
}

/// What a field bears (the `crop` layer of entity.wgsl: 0 ripe grain, 1 young grain, 2 vegetables, 3 ploughed, 4 pasture,
/// 5 rice, 6 vines, 7 stubble) and what stands round it.
pub(super) fn field_crop(f: &super::settlement::Field, region: &str, era: &str) -> (u32, &'static str) {
    let h = field_hash(f);
    let pick = |n: u64| (h >> 8) % n;
    let (crop, boundary) = match f.kind.as_str() {
        "cemetery" => (4, "stone"),
        "paddies" => (5, "bund"),
        "strips" => ([0, 1, 3, 7, 4, 2][pick(6) as usize], ""),
        "open_field" => ([0, 0, 1, 3, 7, 4][pick(6) as usize], if pick(5) == 0 { "hedge" } else { "" }),
        "gardens" => ([2, 2, 1, 3, 6][pick(5) as usize], if matches!(era, "prehistoric" | "ancient" | "medieval") { "wattle" } else { "hedge" }),
        "terraces" => ([1, 6, 2][pick(3) as usize], "stone"),
        _ => ([0, 1, 7, 3, 4, 0][pick(6) as usize], if region == "western_europe" { ["hedge", "stone"][pick(2) as usize] } else { "rail" }),
    };
    // rice country: cereal fields are paddies
    if matches!(region, "east_asia" | "south_east_asia") && matches!(crop, 0 | 7) { (5, "bund") } else { (crop, boundary) }
}

/// What tells one field from another: its place, to a few metres, and nothing else. (By its number too, every field of a
/// village changed its crop when one far away was left out.)
fn field_hash(f: &super::settlement::Field) -> u64 {
    let [x, z] = f.centre.map(|c| (c / 4.0).round() as i32);
    fxhash(&format!("{x}/{z}/{}", f.kind))
}

/// A field: crops in rows draped on the ground (the plants in them are grown by grass.wgsl), and a boundary that suits the place (hedges, dry stone
/// walls, post and rail, paddy bunds; open-field strips have none).
fn draw_field(pt: &mut Painter, f: &super::settlement::Field) {
    let h = field_hash(f);
    let (crop, boundary) = field_crop(f, &pt.region, &pt.era);
    let c = Vec2::from(f.centre);
    let size = Vec2::from(f.size);
    // (a pasture is the land's own grass, with its blades: a painted sheet over it had none)
    if f.kind != "cemetery" && crop != 4 {
        draw_patch_ex(pt, "field", c, size, f.angle_deg, &format!("crop:{crop}"), 0.0, 2.0); // (fine enough for the plants to stand on it)
    }
    if boundary.is_empty() {
        return;
    }
    // posts every ~3 m round the edge, a gap for a gate
    let corners = f.obb.corners();
    let origin = Vec3::new(c.x, pt.e.ground(c.x, c.y), c.y);
    let to_local = pt.local_frame(origin);
    let mut posts = vec![];
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let n = (a.distance(b) / 3.0).ceil().max(1.0) as usize;
        for j in 0..n {
            let q = a.lerp(b, j as f32 / n as f32);
            posts.push(to_local(Vec3::new(q.x, pt.e.ground(q.x, q.y), q.y)).to_array());
        }
    }
    if let Some(p0) = posts.first().copied() {
        posts.push(p0);
    }
    let spec = super::kit::FenceSpec { kind: boundary.into(), posts, seed: h };
    let name = format!("arch:f{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
    let data = json!({"kind": "field_boundary", "boundary": boundary, "kit": {"f": spec}});
    let sp = spec.clone();
    pt.put_kit("fence", name, move || super::kit::fence(&sp), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
    // a hedge that was let grow here and there: thorn bushes and now and then a full tree stand in its line
    if boundary == "hedge" && f.kind != "gardens" {
        for k in 0..4 {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            let n = (a.distance(b) / 7.0) as usize;
            for j in 1..n {
                let q = a.lerp(b, (j as f32 + 0.6 * (place_dice(a, j as u32) - 0.5)) / n as f32);
                let die = place_dice(q, 21);
                let (mesh, tall) = if die < 0.10 { ("tree:oak", 0.62) } else if die < 0.42 { (["tree:maple", "tree:oak"][(die < 0.25) as usize], 0.24 + 0.10 * place_dice(q, 22)) } else { continue };
                pt.put_tree(mesh, Vec3::new(q.x, pt.e.ground(q.x, q.y), q.y), tall, json!({"kind": "hedgerow"}));
            }
        }
    }
}

pub(super) fn fxhash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// What is left of the wall from `a` to `b` once the openings (centre and radius) are taken out.
fn wall_runs(a: Vec2, b: Vec2, gates: &[(Vec2, f32)]) -> Vec<[Vec2; 2]> {
    let len = a.distance(b);
    if len < 0.01 {
        return vec![];
    }
    let dir = (b - a) / len;
    let mut runs = vec![[0.0, len]];
    for (g, r) in gates {
        let along = (*g - a).dot(dir);
        let off = (*g - a).perp_dot(dir).abs();
        if off >= *r {
            continue;
        }
        let half = (r * r - off * off).sqrt();
        runs = runs.iter().flat_map(|q| [[q[0], q[1].min(along - half)], [q[0].max(along + half), q[1]]]).filter(|q| q[1] - q[0] > 0.3).collect();
    }
    runs.iter().map(|q| [a + dir * q[0], a + dir * q[1]]).collect()
}

/// The line of a street, at the height its slabs have at the back of the pavement (level with the middle of the
/// carriageway where the street comes to a junction, lower between).
pub(super) fn slab_line(r: &super::roads::Road) -> Vec<Vec3> {
    let bd = Bed::new(r);
    bd.xz.iter().zip(&bd.dist).map(|(p, s)| Vec3::new(p.x, bd.sample(*s).top(r.width_m * 0.5) + KERB, p.y)).collect()
}

/// The height of the slabs at a point on the pavement of a street, if it is on one.
fn slab_at(plan: &SettlementPlan, p: Vec2) -> Option<f32> {
    plan.roads.iter().filter(|r| r.drawn_sidewalk() > 0.0).find_map(|r| {
        let hw = r.width_m * 0.5;
        let l = r.xz();
        let d = geom::dist_point_poly(p, &l).0;
        if d > hw || d < hw - r.drawn_sidewalk() {
            return None;
        }
        let bd = Bed::new(r);
        // how far along: at the nearest point of the line
        let mut best = (f32::MAX, 0.0);
        for (i, w) in l.windows(2).enumerate() {
            let t = ((p - w[0]).dot(w[1] - w[0]) / (w[1] - w[0]).length_squared().max(1e-6)).clamp(0.0, 1.0);
            let off = w[0].lerp(w[1], t).distance(p);
            if off < best.0 {
                best = (off, bd.dist[i] + (bd.dist[i + 1] - bd.dist[i]) * t);
            }
        }
        Some(bd.sample(best.1).top(d) + KERB)
    })
}

/// The hydrants of a plan: they stand on the slabs, so they move with a street that is laid again.
fn draw_hydrants(pt: &mut Painter, plan: &SettlementPlan) {
    for f in plan.features.iter().filter(|f| f.kind == "hydrant") {
        draw_feature(pt, f, &[], plan);
    }
}

fn draw_feature(pt: &mut Painter, f: &super::settlement::Feature, footprints: &[Obb], plan: &SettlementPlan) {
    let p = Vec3::from(f.pos);
    let s = Vec3::from(f.size);
    let d = json!({"feature": f.kind});
    let yaw = [f.yaw_deg, 0.0, 0.0];
    // props from the kit
    if matches!(f.kind.as_str(), "street_light" | "lamp" | "lantern" | "torch" | "well" | "pump" | "standpipe" | "hydrant" | "bus_stop" | "market_cross" | "statue" | "fountain" | "fire_pit" | "market_stall" | "bench") || super::grounds::KINDS.contains(&f.kind.as_str()) {
        let spec = super::kit::PropSpec { kind: f.kind.clone(), era: pt.era.clone(), seed: match f.kind.as_str() { "market_stall" | "filter_bed" => (f.pos[0].to_bits() as u64) % 4, "hydrant" => (f.pos[0].to_bits() as u64) % super::hydrant::KINDS, _ => 0 } };
        let (_, _, cy) = super::kit::prop_m(&spec);
        let slab = if f.kind == "hydrant" { slab_at(plan, Vec2::new(p.x, p.z)) } else { None };
        let g = slab.unwrap_or_else(|| pt.e.ground(p.x, p.z));
        // lamps light up
        if matches!(f.kind.as_str(), "street_light" | "lamp" | "lantern" | "torch") {
            let modern = !matches!(pt.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern" | "industrial");
            pt.light = Some(if modern {
                EntityLight { color: "#ffdcae".into(), brightness: 85.0, range: 38.0, spot: 146.0, offset: [0.0, 7.5 - cy, 1.7], direction: [0.0, -1.0, 0.0], dusk: true, ..Default::default() }
            } else {
                EntityLight { color: "#ffc27a".into(), brightness: 5.0, range: 15.0, offset: [0.0, 3.5 - cy, 0.0], flicker: if pt.era == "industrial" { 0.0 } else { 0.25 }, dusk: true, ..Default::default() }
            });
        }
        pt.put_furniture(spec, Vec3::new(p.x, g, p.z), f.yaw_deg, !matches!(f.kind.as_str(), "fire_pit"));
        return;
    }
    if f.kind == "gatehouse" {
        // stands from below the lowest ground under it; its passage is at the level of the street
        let g = pt.e.ground(p.x, p.z);
        let turn = Quat::from_rotation_y(f.yaw_deg.to_radians());
        let low = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, z)| p + turn * Vec3::new(s.x * x, 0.0, s.z * z)).iter().map(|q| pt.e.ground(q.x, q.z)).fold(g, f32::min);
        let spec = super::kit::KitSpec {
            form: "gatehouse".into(),
            category: "defensive".into(),
            building: "gatehouse".into(),
            era: pt.era.clone(),
            region: pt.region.clone(),
            tier: "middle".into(),
            wall: "stone".into(),
            roof: "none".into(),
            w: s.x,
            d: s.z,
            floors: 2,
            floor_h: s.y * 0.5,
            plinth: ((g - low + 0.6) * 4.0).ceil() / 4.0,
            params: [("gate_w".to_string(), s.x - 8.0)].into(),
            ..Default::default()
        };
        let (size, cy) = super::kit::building_box(&spec);
        let sp = spec.clone();
        pt.put_kit("gatehouse", spec.key(), move || super::kit::building_unit(&sp), Vec3::new(p.x, g + 0.02 + cy, p.z), yaw, size, [0.66, 0.64, 0.6], false, json!({"feature": f.kind, "kit": {"b": spec}}));
        // what one bumps into: the piers beside the passage and the storey over it, inside the masonry
        let (street, h) = (s.x - 8.0, s.y);
        let head = super::kit::gate_head(street, h);
        let pier = (s.x - street) * 0.5;
        for (x, y, size) in [(-0.5, 0.0, Vec3::new(pier, h, s.z)), (0.5, 0.0, Vec3::new(pier, h, s.z)), (0.0, head + 0.05, Vec3::new(street, h - head - 0.05, s.z))] {
            // (the wall stands back between its towers)
            let back = (pier * 0.5).max(1.0) * 0.6;
            let c = p.with_y(g) + turn * Vec3::new(x * (street + pier), y + size.y * 0.5, back * 0.5);
            pt.put("gatehouse", "cube", c, yaw, size - Vec3::new(0.3, 0.1, 0.4 + back), [0.5, 0.48, 0.44], 0.0, true, json!({"feature": "gatehouse_core"}));
        }
        return;
    }
    if matches!(f.kind.as_str(), "runway" | "apron" | "parking" | "drive" | "yard" | "helipad" | "pad" | "cemetery") {
        let surface = match f.kind.as_str() {
            "runway" | "apron" | "parking" | "drive" => "asphalt",
            "helipad" | "pad" => "concrete",
            "cemetery" => "grass",
            _ => "gravel",
        };
        let future = matches!(pt.era.as_str(), "near_future" | "far_future");
        if future && matches!(f.kind.as_str(), "parking" | "yard") && s.x.min(s.z) > 12.0 {
            // the future has fewer cars: lots become shaded plazas with trees in a grid and benches
            draw_patch(pt, "plaza", Vec2::new(p.x, p.z), Vec2::new(s.x, s.z), f.yaw_deg, "stone_paving");
            let a = f.yaw_deg.to_radians();
            let (ax, az) = (Vec2::new(a.cos(), -a.sin()), Vec2::new(a.sin(), a.cos()));
            let step = 9.0f32;
            let (nx, nz) = (((s.x - 6.0) / step).floor().max(0.0) as i32, ((s.z - 6.0) / step).floor().max(0.0) as i32);
            for i in 0..=nx {
                for j in 0..=nz {
                    let q = Vec2::new(p.x, p.z) + ax * ((i as f32 - nx as f32 * 0.5) * step) + az * ((j as f32 - nz as f32 * 0.5) * step);
                    // the lot wraps its building: no trees or benches in or against it
                    if footprints.iter().any(|o| o.grow(3.0).contains(q)) {
                        continue;
                    }
                    let g = pt.e.ground(q.x, q.y);
                    let sp = ["tree:maple", "tree:beech", "tree:oak"][((i * 7 + j * 3) as usize) % 3];
                    pt.put_tree(sp, Vec3::new(q.x, g, q.y), 0.8, d.clone());
                    if (i + j) % 2 == 0 {
                        let spec = super::kit::PropSpec { kind: "bench".into(), era: pt.era.clone(), seed: 0 };
                        let bq = q + ax * 2.2;
                        let gb = pt.e.ground(bq.x, bq.y);
                        pt.put_furniture(spec, Vec3::new(bq.x, gb, bq.y), f.yaw_deg + 90.0, true);
                    }
                }
            }
            return;
        }
        draw_patch(pt, &f.kind, Vec2::new(p.x, p.z), Vec2::new(s.x.max(2.0), s.z.max(2.0)), f.yaw_deg, surface);
        return;
    }
    match f.kind.as_str() {
        "street_light" | "lamp" | "lantern" | "torch" => {
            let h = s.y.max(4.0);
            pt.put("street_light", "cylinder", p + Vec3::Y * h * 0.5, yaw, Vec3::new(0.15, h, 0.15), [0.2, 0.2, 0.22], 0.0, false, d.clone());
            pt.put("street_light", "sphere", p + Vec3::Y * h, yaw, Vec3::splat(0.45), [1.0, 0.92, 0.75], 3.0, false, d);
        }
        "well" | "fountain" | "standpipe" | "pump" | "cistern" | "market_cross" | "statue" | "fire_pit" | "hydrant" => {
            let col = match f.kind.as_str() {
                "hydrant" => [0.8, 0.15, 0.1],
                "fountain" => [0.7, 0.72, 0.75],
                "fire_pit" => [0.25, 0.2, 0.18],
                _ => [0.55, 0.52, 0.48],
            };
            pt.put(&f.kind, "cylinder", p + Vec3::Y * s.y * 0.5, yaw, s, col, 0.0, true, d);
        }
        "runway" | "apron" | "parking" | "drive" | "cemetery" | "yard" | "helipad" | "pad" => {
            let col = match f.kind.as_str() {
                "runway" | "apron" => [0.22, 0.22, 0.24],
                "parking" | "drive" | "pad" | "helipad" => [0.3, 0.3, 0.32],
                "cemetery" => [0.36, 0.5, 0.3],
                _ => [0.5, 0.45, 0.36],
            };
            pt.put(&f.kind, "cube", p + Vec3::Y * 0.05, yaw, Vec3::new(s.x, s.y.max(0.1) + 0.3, s.z), col, 0.0, false, d);
        }
        "tree" => {
            pt.put_tree("tree:oak", p, 1.0, d);
        }
        _ => {
            pt.put(&f.kind, "cube", p + Vec3::Y * s.y * 0.5, yaw, s.max(Vec3::splat(0.2)), [0.55, 0.45, 0.35], 0.0, true, d);
        }
    }
}

#[cfg(test)]
mod road_tests {
    use super::*;

    /// The base wall reaches the ground all round the house, also where the pavement beside it was cut into a slope.
    #[test]
    fn base_walls_reach_the_ground_beside_them() {
        let b = super::super::settlement::Site {
            obb: Obb { c: Vec2::new(40.0, 10.0), half: Vec2::new(12.0, 8.0), angle: 0.3 },
            size: [24.0, 16.0],
            floors: 5,
            floor_height_m: 3.5,
            floor_y: 20.0,
            pad: Some(19.6),
            land: Default::default(),
            ground_min: 19.0,
            ..Default::default()
        };
        let flat = super::seated_on(&b, &|_, _| 19.5);
        assert_eq!(flat.plinth, super::kit_spec(&b).plinth, "level ground: as planned");
        let slope = |x: f32, _: f32| 19.5 - (52.0 - x).max(0.0) * 0.08;
        let s = super::seated_on(&b, &slope);
        for p in b.obb.corners() {
            assert!(b.floor_y - s.plinth < slope(p.x, p.y), "a gap under the corner {p}: {} deep", s.plinth);
        }
        assert!(super::seated_on(&b, &|_, _| -30.0).plinth <= flat.plinth + 4.0, "not down to the sea bed");
        // the ground beside it, for the dirt on its walls: each end of the front, and the back
        let f = super::foot_line(&b, b.floor_y - s.plinth, &slope);
        let ends = [-1.0, 1.0].map(|x: f32| b.obb.to_world(Vec2::new(x * b.obb.half.x, -b.obb.half.y - 0.5)));
        for (i, p) in ends.into_iter().enumerate() {
            let y = b.floor_y - s.plinth + ((f >> (8 * i)) & 255) as f32 * 0.05;
            assert!((y - slope(p.x, p.y)).abs() < 0.03, "{y} for {}", slope(p.x, p.y));
        }
        assert_eq!(super::foot_line(&b, 90.0, &slope), 1, "never 0");
    }

    #[test]
    fn town_walls_run_up_to_their_gates() {
        let (a, b) = (Vec2::ZERO, Vec2::X * 40.0);
        assert_eq!(wall_runs(a, b, &[]), vec![[a, b]]);
        assert_eq!(wall_runs(a, b, &[(Vec2::X * 20.0, 5.0)]), vec![[a, Vec2::X * 15.0], [Vec2::X * 25.0, b]]);
        // a gate at a corner takes the end of the wall, one elsewhere takes nothing
        assert_eq!(wall_runs(a, b, &[(b, 5.0), (Vec2::new(20.0, 9.0), 5.0)]), vec![[a, Vec2::X * 35.0]]);
    }

    use crate::architect::{grading, junctions, kit, roads::{Road, Router, Structure}, Library, terrain::Flat};

    fn extend(mut roads: [Road; 2]) -> [Road; 2] {
        junctions::reach_roads(&mut roads, &[], &Flat { h: 60.0, water: 40.0 });
        roads
    }

    fn street(a: Vec2, b: Vec2) -> Road {
        let rs = Library::get().resolve(&Default::default()).unwrap();
        let ground = Flat { h: 60.0, water: 40.0 };
        let router = Router { g: &ground, rs: &rs, seed: 1 };
        let mut r = router.build(1, &rs.roads.street_class, &[a, b], "test").unwrap();
        r.width_m = 10.0;
        r.sidewalk_m = 2.0;
        r
    }

    fn main_road() -> Road {
        street(-Vec2::X * 50.0, Vec2::X * 50.0)
    }

    #[test]
    fn extend_only_towards_an_at_grade_street() {
        for gap in [0.0, 4.0, 15.0, 15.5] {
            let mut side = street(Vec2::Y * (5.0 + gap), Vec2::Y * 80.0);
            side.structures.push(Structure { kind: "bridge".into(), from_m: 35.0, to_m: 45.0, max_m: 3.0 });
            let joined = extend([main_road(), side]);
            let extra = if gap <= 15.0 { gap + 5.0 } else { 0.0 };
            assert!((joined[1].points[0][2] - (gap + 5.0 - extra)).abs() < 0.001);
            assert!((joined[1].structures[0].from_m - 35.0 - extra).abs() < 0.001);
        }
        let parallel = street(Vec2::new(-20.0, 9.0), Vec2::new(20.0, 9.0));
        let mut elevated = street(Vec2::Y * 60.0, Vec2::Y * 9.0);
        elevated.points.last_mut().unwrap()[1] += 6.0;
        for r in [parallel, elevated] {
            assert_eq!(extend([main_road(), r.clone()])[1].points, r.points);
        }
    }

    #[test]
    fn extended_t_on_a_slope_shares_the_graded_surface() {
        struct Slope;
        impl Ground for Slope {
            fn height(&self, x: f32, z: f32) -> f32 { 80.0 + 0.04 * x + 0.06 * z }
            fn water_level(&self) -> f32 { 40.0 }
        }
        let rs = Library::get().resolve(&Default::default()).unwrap();
        let router = Router { g: &Slope, rs: &rs, seed: 1 };
        let make = |a, b| {
            let mut road = router.build(1, &rs.roads.street_class, &[a, b], "test").unwrap();
            road.width_m = 10.0;
            road.sidewalk_m = 2.0;
            road
        };
        let mut roads = [make(-Vec2::X * 90.0, Vec2::X * 90.0), make(Vec2::Y * 17.0, Vec2::Y * 100.0)];
        junctions::reach_roads(&mut roads, &[], &Slope);
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let [host, arm] = roads.each_ref().map(Bed::new);
        let level = host.sample(90.0).y;
        assert_eq!(arm.sample(0.0).y, level);
        assert!(arm.sample(80.0).y > level + 1.0);
        let offsets = kit::road_offsets(10.0, 2.0);
        let ground = |x, z| Slope.height(x, z);
        let p = road_row(&host, 87.0, &offsets, &ground)[7];
        let q = road_row(&arm, 3.0, &offsets, &ground)[7];
        assert!(p.distance(q) < 0.001 && (p.y - level).abs() < 0.001);
        for r in &roads {
            assert!(r.steepest_pct <= r.max_grade_pct + 0.01);
            assert_eq!(r.ground.len(), r.points.len());
            assert_eq!(r.water.len(), r.points.len());
            assert_eq!(r.junction.len(), r.points.len());
        }
        let edits = road_edits(&roads[1..], "Terra", &Slope);
        assert!(edits[0].z.abs() < 0.001 && (edits[0].height + PAVEMENT - level).abs() < 0.001);
    }

    #[test]
    fn t_mouth_is_asphalt_with_matching_round_returns() {
        let mut roads = extend([main_road(), street(Vec2::Y * 9.0, Vec2::Y * 65.0)]);
        let flat = |_, _| 60.0;
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let beds = roads.each_ref().map(Bed::new);
        let offsets = kit::road_offsets(10.0, 2.0);
        let row = |k, s| road_row(&beds[k], s, &offsets, &flat);
        let centre = row(0, 50.0);
        assert!(centre[7..].iter().all(|p| *p == centre[7]));
        assert!(centre[2].y > centre[3].y + 0.14, "far kerb stays up");
        assert!(row(1, 0.0)[5].distance(centre[5]) < 0.02);
        for (s, j) in [(47.0, 7), (53.0, 3)] {
            let p = row(0, s)[7];
            assert!(p.distance(row(1, 3.0)[j]) < 0.02);
            let radius = Vec2::new(p.x.abs() - 6.5, p.z - 6.5).length();
            assert!((radius - 3.5).abs() < 0.001);
        }
        let dist = beds[0].rows();
        let rows = dist.iter().map(|&s| row(0, s).iter().map(|v| v.to_array()).collect()).collect();
        let mesh = kit::road(&kit::RoadSpec { width: 10.0, sidewalk: 2.0, lanes: 2, surface: "asphalt".into(), rows, dist, offsets, ..Default::default() }, "");
        assert!(mesh.vertices.iter().any(|v| v.flags & 255 == kit::M_CURB));
        for v in &mesh.vertices {
            if v.pos[0].abs() < 2.99 && v.pos[2] > 0.0 {
                assert_eq!(v.flags & 255, kit::M_ASPHALT);
                let layer = (v.flags >> 20) & 255;
                assert_eq!(layer & 15, 0, "no lane paint across the mouth");
                assert_ne!(layer >> 4, 0, "keep the asphalt width for shading");
            }
        }
    }

    #[test]
    fn kerbs_are_low_at_drives_but_not_in_corners() {
        let mut roads = extend([main_road(), street(Vec2::Y * 9.0, Vec2::Y * 65.0)]);
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let drop = |s| super::super::yards::Crossing { s, side: 1.0, half: 1.5 };
        let bed = Bed::new(&roads[0]).with_drops(vec![drop(20.0), drop(47.0)]);
        assert_eq!(bed.drops.len(), 1, "none in the corner of the side street");
        assert!([17.6, 18.5, 21.5, 22.4].iter().all(|s| bed.rows().iter().any(|r| (r - s).abs() < 0.001)));
        let offsets = kit::road_offsets(10.0, 2.0);
        // the step at the kerb, and how the back of the pavement lies against a full one
        let at = |s: f32| {
            let r = road_row(&bed, s, &offsets, &|_, _| 60.0);
            let full = road_row(&Bed::new(&roads[0]), s, &offsets, &|_, _| 60.0);
            (r[8].y - r[7].y, r[9].y - full[9].y, r[2].y - full[2].y)
        };
        let (step, back, across) = at(20.0);
        assert!((0.01..0.04).contains(&step), "{step}");
        assert!(back.abs() < 1e-4 && across == 0.0, "{back} {across}");
        assert!(at(17.0).0 > 0.14 && at(23.0).0 > 0.14);
    }

    #[test]
    fn elevated_crossing_keeps_its_clearance_and_kerbs() {
        let mut roads = [main_road(), street(-Vec2::Y * 50.0, Vec2::Y * 50.0)];
        for p in &mut roads[1].points {
            p[1] += 6.0;
        }
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        assert!(roads.iter().all(|r| r.mouths.is_empty() && !r.junction.contains(&true)));
        assert_eq!(Bed::new(&roads[1]).sample(50.0).y, 66.0);
    }

    #[test]
    fn through_crossing_opens_all_four_arms_unless_bridged() {
        let mut roads = [main_road(), street(Vec2::new(-30.0, -40.0), Vec2::new(30.0, 40.0))];
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        let beds = roads.each_ref().map(Bed::new);
        for b in &beds {
            assert_eq!(b.road.mouths.len(), 2);
            for side in [-1.0, 1.0] {
                assert!(b.edge(50.0, side).open);
                assert!(!b.edge(65.0, side).open);
            }
        }
        roads[0].structures.push(Structure { kind: "bridge".into(), from_m: 40.0, to_m: 60.0, max_m: 5.0 });
        grading::join(&mut roads.iter_mut().collect::<Vec<_>>());
        assert!(roads.iter().all(|b| b.mouths.is_empty()));
    }
}

/// A building's furnished interior on its own (floors, walls, stairs, furniture, lights).
#[allow(clippy::too_many_arguments)]
pub fn draw_building(e: &mut dyn Canvas, p: &BuildingPlan, o: Obb, floor: f32, roof: bool, tags: Vec<String>, body: String, left: usize, region: String, era: String, interior: String) -> (Vec<u32>, BTreeMap<String, u32>) {
    draw_storeys(e, p, o, floor, roof, tags, body, left, region, era, interior, None)
}

/// `draw_building` with the doors, furniture and signs of only the storeys from `near.0` to `near.1`; the rooms' walls,
/// floors and stairs are there on all of them.
#[allow(clippy::too_many_arguments)]
pub fn draw_storeys(e: &mut dyn Canvas, p: &BuildingPlan, o: Obb, floor: f32, roof: bool, tags: Vec<String>, body: String, left: usize, region: String, era: String, interior: String, near: Option<(u32, u32)>) -> (Vec<u32>, BTreeMap<String, u32>) {
    let mut pt = Painter::new(e, tags, body, left, region, era);
    pt.interior = interior;
    pt.storeys = near;
    super::interior::draw(&mut pt, p, o, floor, roof);
    pt.upload();
    (pt.ids, pt.skipped)
}
