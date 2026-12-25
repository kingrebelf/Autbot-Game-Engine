//! Building distance tiers: what a built place shows at each distance from the player.
//!
//! - beyond `cluster_m`: **cluster**. The buildings and street props of each 200 m block of a stored plan are
//!   hidden and one merged proxy mesh (a box per building, in its colour) stands in for them.
//! - `facade_m` .. `cluster_m`: **exterior**. The building-kit meshes as built.
//! - `near_m` .. `facade_m`: **facade**. The same meshes; up close the kit's glass shows rooms behind it (interior
//!   mapping in shaders/entity.wgsl, lamps on in some rooms after dark), which only reads at this range.
//! - within `near_m` of a front door: **near**. The building's furnished interior (floorplan.rs: rooms, doors,
//!   stairs, furniture, lights) is spawned inside the shell, nearest first, at most `max_interiors` at once, and
//!   taken away again when the player walks off.
//! - within `enter_m` of the door or inside the footprint: **inside**. The shell stops colliding (and is hidden from the doorway on)
//!   so the player walks into the furnished rooms.
//!
//! Proxies and interiors are runtime only (tag `lod_transient`): scenes are saved without them.

use super::agent;
use super::settlement::Site;
use crate::engine::Engine;
use glam::{Vec2, Vec3};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub struct LodSettings {
    pub enabled: bool,
    /// Interiors within this distance of a door.
    pub near_m: f32,
    /// Detailed facades (window interiors) within this distance.
    pub facade_m: f32,
    /// Blocks beyond this distance become merged cluster proxies.
    pub cluster_m: f32,
    /// Most interiors loaded at once.
    pub max_interiors: usize,
    /// Walking this close to a door (or inside the footprint) opens the shell.
    pub enter_m: f32,
    /// Side of the square blocks merged into one proxy.
    pub block_m: f32,
}

impl Default for LodSettings {
    fn default() -> Self {
        LodSettings { enabled: true, near_m: 100.0, facade_m: 500.0, cluster_m: 2000.0, max_interiors: 3, enter_m: 6.0, block_m: 200.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Inside,
    Near,
    Facade,
    Exterior,
    Cluster,
}

/// This close to its door the shell stops being drawn, so the way in is open to see.
const DOORWAY_M: f32 = 1.3;

/// The representation for a building at `dist` metres (from its door for the near tiers).
pub fn tier_for(dist: f32, s: &LodSettings) -> Tier {
    if dist <= s.enter_m {
        Tier::Inside
    } else if dist <= s.near_m {
        Tier::Near
    } else if dist <= s.facade_m {
        Tier::Facade
    } else if dist <= s.cluster_m {
        Tier::Exterior
    } else {
        Tier::Cluster
    }
}

/// Which interiors to have loaded: the nearest candidates within `near_m`, at most `max_interiors`.
pub fn pick_interiors<K: Clone>(cands: &[(K, f32)], s: &LodSettings) -> Vec<K> {
    let mut c: Vec<&(K, f32)> = cands.iter().filter(|(_, d)| *d <= s.near_m).collect();
    c.sort_by(|a, b| a.1.total_cmp(&b.1));
    c.into_iter().take(s.max_interiors).map(|(k, _)| k.clone()).collect()
}

/// Up to this many storeys are furnished all at once; a taller building has the storey the player is on, and the ones
/// above and below it.
const STOREYS_AT_ONCE: u32 = 3;

/// Buildings that get a streamed interior: kit-drawn boxes of a size whose furniture fits the entity budget.
pub fn has_interior(b: &Site) -> bool {
    let open = matches!(b.form.as_str(), "park" | "pitch" | "rail_yard" | "construction_site" | "airfield" | "airport" | "vertiport" | "parking" | "fountain" | "stepwell" | "stadium" | "arena" | "bowl" | "half_bowl" | "racetrack" | "enclosure" | "stone_circle" | "mound" | "pyramid" | "needle" | "tether");
    let floor_area = b.size[0] * b.size[1] * b.floors.max(1) as f32;
    // a public building of any size has its rooms, a few storeys of them furnished at a time (`STOREYS_AT_ONCE`)
    super::terminal::plans(&b.building) || !open && (floor_area <= 3000.0 && b.floors <= 6 || super::civic::has(&b.building) && floor_area <= 90_000.0)
}

/// How far a building is from someone for its interior: from its door, but a terminal from its nearest wall (it has
/// doors all round, and a pier's is at its far end).
pub fn reach(b: &Site, p: Vec2) -> f32 {
    if super::terminal::plans(&b.building) {
        let q = b.obb.to_local(p).abs() - b.obb.half;
        q.max(Vec2::ZERO).length()
    } else {
        Vec2::from(b.door).distance(p)
    }
}

struct Block {
    centre: Vec2,
    /// entities hidden when the block is clustered
    ids: Vec<u32>,
    proxy: Option<u32>,
    clustered: bool,
}

struct Interior {
    ids: Vec<u32>,
    /// The storey the furnished ones are centred on (None: every storey is furnished).
    level: Option<u32>,
    /// Rooms being worked out on another thread, or being put into the world a few at a time.
    job: Option<Job>,
    /// what of it is drawn only while the shell is not (all but the lamps, whose light falls out of the windows): the
    /// modelled building is not a plain box, and its rooms would show where it is smaller than its footprint
    rooms: Vec<u32>,
    shell: Option<u32>,
    /// the shell lets the player through (its door is near)
    shell_open: bool,
    /// the shell is not drawn (the player is in the doorway or inside)
    shell_hidden: bool,
    /// the shell's collider as built
    shell_collider: bool,
}

struct Job {
    level: Option<u32>,
    rx: std::sync::mpsc::Receiver<agent::Drawn>,
    drawn: Option<agent::Drawn>,
    /// Entities of it that are in the world already.
    ids: Vec<u32>,
    /// Those of them that are not lamps.
    rooms: Vec<u32>,
}

/// Entities and meshes put into the world per frame while an interior arrives, so that walking up to a hospital does
/// not hold the game up.
const ENTITIES_A_FRAME: usize = 160;
const MESHES_A_FRAME: usize = 24;

/// Put what the interiors' threads have ready into the world: a slice of each, or all of it (`now`: the player is at
/// the door, or a picture is being taken, and it waits for the thread too).
fn deliver(e: &mut Engine, st: &mut State, now: impl Fn(&(String, usize)) -> bool) {
    let (mut gone, mut shown): (HashSet<u32>, HashSet<u32>) = Default::default();
    for (k, it) in st.interiors.iter_mut() {
        let Some(job) = it.job.as_mut() else { continue };
        let all = now(k);
        if job.drawn.is_none() {
            use std::sync::mpsc::TryRecvError;
            job.drawn = match if all { job.rx.recv().map_err(|_| TryRecvError::Disconnected) } else { job.rx.try_recv() } {
                Ok(d) => Some(d),
                Err(TryRecvError::Empty) => continue,
                // (rooms that could not be planned: the building stays shut)
                Err(TryRecvError::Disconnected) => Some(agent::Drawn::default()),
            };
        }
        let Some(d) = job.drawn.as_mut() else { continue };
        // (with a shell round them the rooms stay out of sight until all of them are there and the player is in the doorway)
        let done = d.put(e, &mut job.ids, &mut job.rooms, it.shell.is_some(), if all { (usize::MAX, usize::MAX) } else { (ENTITIES_A_FRAME, MESHES_A_FRAME) });
        if done {
            // the new rooms stand: the ones they replace go
            gone.extend(std::mem::replace(&mut it.ids, std::mem::take(&mut job.ids)));
            it.rooms = std::mem::take(&mut job.rooms);
            if it.shell_hidden {
                shown.extend(it.rooms.iter().copied());
            }
            it.level = job.level;
            it.job = None;
        }
    }
    if !shown.is_empty() {
        e.scripts.ctx.borrow_mut().entities.iter_mut().filter(|x| shown.contains(&x.id)).for_each(|x| x.hidden = false);
    }
    if !gone.is_empty() {
        remove(e, &gone);
        e.gc_generated_meshes();
    }
}

#[derive(Default)]
struct State {
    settings: Option<LodSettings>,
    generation: u64,
    indexed: bool,
    blocks: Vec<Block>,
    /// World cells loaded when last looked: what a cell brings back is not hidden yet.
    cells_seen: u64,
    /// (plan, site id) -> the building's entity
    shells: HashMap<(String, usize), u32>,
    interiors: BTreeMap<(String, usize), Interior>,
    acc: f32,
    last: Value,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

fn settings(st: &State) -> LodSettings {
    st.settings.clone().unwrap_or_default()
}

/// Called every frame from Engine::update; does its work four times a second.
pub fn tick(e: &mut Engine, dt: f32) {
    let run = with(|st| {
        st.acc += dt;
        if st.acc < 0.25 {
            return false;
        }
        st.acc = 0.0;
        true
    });
    if run {
        update(e);
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = g.as_mut().filter(|st| st.interiors.values().any(|it| it.job.is_some())) {
        deliver(e, st, |_| false);
    }
}

/// Bring the tiers up to date now (screenshots, after the camera was placed).
pub fn refresh(e: &mut Engine) {
    update(e);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let waiting = g.as_mut().is_some_and(|st| {
        let w = st.interiors.values().any(|it| it.job.is_some());
        deliver(e, st, |_| true);
        w
    });
    drop(g);
    if waiting {
        // the shell opens now that there are rooms behind it
        update(e);
    }
}

/// Remove entities by id (and free kit meshes nobody uses).
fn remove(e: &mut Engine, ids: &HashSet<u32>) {
    if ids.is_empty() {
        return;
    }
    e.scripts.ctx.borrow_mut().entities.retain(|x| !ids.contains(&x.id));
}

/// Drop every proxy and interior (and show everything again).
fn reset(e: &mut Engine, st: &mut State) {
    let mut gone: HashSet<u32> = HashSet::new();
    let mut show: HashSet<u32> = HashSet::new();
    let mut collide: HashSet<u32> = HashSet::new();
    for b in st.blocks.drain(..) {
        gone.extend(b.proxy);
        if b.clustered {
            show.extend(b.ids);
        }
    }
    for (_, it) in std::mem::take(&mut st.interiors) {
        gone.extend(it.job.into_iter().flat_map(|j| j.ids));
        gone.extend(it.ids);
        if let Some(s) = it.shell.filter(|_| it.shell_open) {
            show.insert(s);
            if it.shell_collider {
                collide.insert(s);
            }
        }
    }
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for x in c.entities.iter_mut() {
            if show.contains(&x.id) {
                x.hidden = false;
            }
            if collide.contains(&x.id) {
                x.collider = true;
            }
        }
    }
    remove(e, &gone);
    st.shells.clear();
    st.indexed = false;
}

/// Undo in `ents` what the distance tiers changed for now: buildings hidden behind a block's proxy or an open
/// interior. Saves and the world store keep the entities as they really are.
pub fn true_look(ents: &mut [crate::scene::Entity]) {
    with(|st| {
        let hidden: HashSet<u32> = st.blocks.iter().filter(|b| b.clustered).flat_map(|b| b.ids.iter().copied()).collect();
        let open: HashMap<u32, bool> = st.interiors.values().filter(|it| it.shell_open).filter_map(|it| it.shell.map(|s| (s, it.shell_collider))).collect();
        if hidden.is_empty() && open.is_empty() {
            return;
        }
        for x in ents {
            if hidden.contains(&x.id) {
                x.hidden = false;
            }
            if let Some(col) = open.get(&x.id) {
                x.hidden = false;
                x.collider |= *col;
            }
        }
    })
}

/// Another world was loaded: the ids remembered here mean nothing in it.
pub fn world_replaced() {
    with(|st| {
        st.blocks.clear();
        st.interiors.clear();
        st.shells.clear();
        st.indexed = false;
    })
}

/// Group each stored plan's buildings and props into blocks and make their proxies.
fn index(e: &mut Engine, st: &mut State, s: &LodSettings) {
    let plans = agent::plan_entities();
    let live: HashSet<String> = plans.iter().map(|(n, _)| n.clone()).collect();
    // interiors of plans that are gone
    let stale: Vec<(String, usize)> = st.interiors.keys().filter(|k| !live.contains(&k.0)).cloned().collect();
    let mut gone: HashSet<u32> = HashSet::new();
    for k in stale {
        if let Some(it) = st.interiors.remove(&k) {
            gone.extend(it.job.into_iter().flat_map(|j| j.ids));
            gone.extend(it.ids);
        }
    }
    // proxies are rebuilt; clustered entities shown again first
    let mut show: HashSet<u32> = HashSet::new();
    for b in st.blocks.drain(..) {
        gone.extend(b.proxy);
        if b.clustered {
            show.extend(b.ids);
        }
    }
    st.shells.clear();
    let mut blocks: BTreeMap<(String, i32, i32), (Vec<u32>, Vec<ProxyBox>)> = BTreeMap::new();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let by_id: HashMap<u32, usize> = c.entities.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
        // what world streaming has put away counts too: a town is often built, or left, out of the player's sight
        let away: Vec<u32> = plans.iter().flat_map(|(_, ids)| ids).filter(|id| !by_id.contains_key(id)).copied().collect();
        let mut stored: HashMap<u32, crate::scene::Entity> = e.world.store.get_many(&away).into_iter().map(|x| (x.id, x)).collect();
        for (plan, ids) in &plans {
            for id in ids {
                let x = match by_id.get(id) {
                    Some(&i) => &mut c.entities[i],
                    None => {
                        let Some(x) = stored.get_mut(id) else { continue };
                        x
                    }
                };
                // (after another scene is loaded a plan's ids may belong to something else)
                if !x.tags.iter().any(|t| t == "architect") {
                    continue;
                }
                if show.contains(&x.id) {
                    x.hidden = false;
                }
                let site = x.data.get("site").and_then(|v| v.as_u64());
                let prop = x.data.get("feature").and_then(|v| v.as_str()).is_some_and(|f| !matches!(f, "runway" | "apron" | "parking" | "drive" | "yard" | "cemetery" | "turning_circle" | "helipad" | "pad"));
                if site.is_none() && !prop {
                    continue;
                }
                let p = Vec3::from(x.position);
                let key = ((p.x / s.block_m).floor() as i32, (p.z / s.block_m).floor() as i32);
                let entry = blocks.entry((plan.clone(), key.0, key.1)).or_default();
                entry.0.push(x.id);
                if let Some(sid) = site {
                    if x.tags.iter().any(|t| t == "building" || t == "landmark") {
                        st.shells.entry((plan.clone(), sid as usize)).or_insert(x.id);
                        entry.1.push(ProxyBox::of(x));
                    }
                }
            }
        }
    }
    remove(e, &gone);
    let body = if e.frame_body == e.cosmos.home { String::new() } else { e.cosmos.bodies[e.frame_body].def.name.clone() };
    let mut meshes = vec![];
    for ((plan, i, j), (ids, boxes)) in blocks {
        let centre = Vec2::new((i as f32 + 0.5) * s.block_m, (j as f32 + 0.5) * s.block_m);
        let mut proxy = None;
        if !boxes.is_empty() {
            let y0 = boxes.iter().map(|b| b.centre.y - b.size.y * 0.5).fold(f32::MAX, f32::min);
            let origin = Vec3::new(centre.x, y0, centre.y);
            let mesh = proxy_mesh(origin, &boxes);
            let name = format!("arch:lod:{}:{i}:{j}", plan.replace(':', "_"));
            meshes.push((name.clone(), mesh));
            let id = e.spawn_entity(crate::scene::Entity {
                mesh: name,
                position: origin.into(),
                tags: vec!["architect".into(), format!("settlement:{plan}"), "lod_proxy".into(), "lod_transient".into()],
                data: json!({"lod": "cluster", "plan": plan, "buildings": boxes.len()}),
                body: body.clone(),
                hidden: true,
                ..Default::default()
            });
            proxy = Some(id);
        }
        st.blocks.push(Block { centre, ids, proxy, clustered: false });
    }
    e.add_generated_meshes(&meshes);
    st.indexed = true;
}

/// A building came apart into `parts` (src/breakables): they are hidden and shown with its block, the merged proxy
/// is drawn without it, and it gets no furnished interior any more.
pub fn building_opened(e: &mut Engine, id: u32, parts: &[u32]) {
    let mut g = STATE.lock().unwrap();
    let Some(st) = g.as_mut() else { return };
    st.shells.retain(|_, s| *s != id);
    let inside: Vec<(String, usize)> = st.interiors.iter().filter(|(_, i)| i.shell == Some(id)).map(|x| x.0.clone()).collect();
    for k in inside {
        let gone: HashSet<u32> = st.interiors.remove(&k).unwrap().ids.into_iter().collect();
        remove(e, &gone);
    }
    let Some(b) = st.blocks.iter_mut().find(|b| b.ids.contains(&id)) else { return };
    b.ids.extend(parts);
    if b.clustered {
        let set: HashSet<u32> = parts.iter().copied().collect();
        e.scripts.ctx.borrow_mut().entities.iter_mut().filter(|x| set.contains(&x.id)).for_each(|x| x.hidden = true);
    }
    redraw_proxy(e, b);
}

/// A building that had come apart was put back whole.
pub fn building_closed(e: &mut Engine, id: u32, parts: &[u32]) {
    let mut g = STATE.lock().unwrap();
    let Some(st) = g.as_mut() else { return };
    let Some(b) = st.blocks.iter_mut().find(|b| b.ids.contains(&id)) else { return };
    b.ids.retain(|x| !parts.contains(x));
    let key = {
        let mut c = e.scripts.ctx.borrow_mut();
        let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { return };
        x.hidden = b.clustered;
        let plan = x.tags.iter().find_map(|t| t.strip_prefix("settlement:")).map(String::from);
        plan.zip(x.data.get("site").and_then(|v| v.as_u64()))
    };
    if let Some((plan, site)) = key {
        st.shells.insert((plan, site as usize), id);
    }
    redraw_proxy(e, b);
}

/// Draw a block's proxy again from the buildings that stand in it now.
fn redraw_proxy(e: &mut Engine, b: &Block) {
    let Some(px) = b.proxy else { return };
    let ids: HashSet<u32> = b.ids.iter().copied().collect();
    let stands = |x: &crate::scene::Entity| x.tags.iter().any(|t| t == "building" || t == "landmark");
    let (mut boxes, at, away) = {
        let c = e.scripts.ctx.borrow();
        let here: Vec<&crate::scene::Entity> = c.entities.iter().filter(|x| ids.contains(&x.id)).collect();
        let live: HashSet<u32> = here.iter().map(|x| x.id).collect();
        let boxes: Vec<ProxyBox> = here.into_iter().filter(|x| stands(x)).map(ProxyBox::of).collect();
        (boxes, c.entities.iter().find(|x| x.id == px).map(|x| (Vec3::from(x.position), x.mesh.clone())), ids.difference(&live).copied().collect::<Vec<u32>>())
    };
    // (what world streaming has put away still stands)
    boxes.extend(e.world.store.get_many(&away).iter().filter(|x| stands(x)).map(ProxyBox::of));
    let Some((origin, old)) = at else { return };
    // (a new name: the old mesh is freed with the others nobody uses)
    static VERSION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("{}:v{n}", old.split(":v").next().unwrap_or(&old));
    if boxes.is_empty() {
        // the last building of the block gone: a speck in place of an empty mesh
        boxes.push(ProxyBox { centre: origin, size: Vec3::splat(0.01), yaw_deg: 0.0, wall: [0.5; 3], roof: [0.5; 3], pitch_m: 0.0, tower: None, windows: None });
    }
    let mesh = proxy_mesh(origin, &boxes);
    e.add_generated_meshes(&[(name.clone(), mesh)]);
    if let Some(x) = e.scripts.ctx.borrow_mut().entities.iter_mut().find(|x| x.id == px) {
        x.mesh = name;
    }
}

/// A building as seen from far away.
pub struct ProxyBox {
    pub centre: Vec3,
    pub size: Vec3,
    pub yaw_deg: f32,
    pub wall: [f32; 3],
    /// colour of the roof (sRGB, as the rules give it) and the height of a pitched one, 0 for a flat roof
    pub roof: [f32; 3],
    pub pitch_m: f32,
    /// a tower's own shape, and how far the middle of its box is over its foot
    pub tower: Option<(f32, std::sync::Arc<crate::treegen::Mesh>)>,
    /// the height of a floor and the window pattern (`M_FACADE` layer) of a building with ordinary windows
    pub windows: Option<(f32, u32)>,
}

/// Homes, shops and offices keep their rows of windows in the distance: which pattern, by age, floors and wall.
fn windows_of(k: &Value) -> Option<(f32, u32)> {
    use super::kit;
    let form = k["form"].as_str().unwrap_or("");
    let floors = k["floors"].as_u64().unwrap_or(1);
    // decks and stands: long openings between solid bands
    if matches!(form, "parking" | "arena" | "stadium" | "bowl" | "mall" | "airport" | "station") && floors > 1 {
        return Some((k["floor_h"].as_f64().unwrap_or(3.5) as f32, kit::far_windows(kit::FAR_RIBBON, 3)));
    }
    let ordinary = matches!(form, "" | "box" | "mansion" | "hotel" | "campus" | "palace" | "fire_station" | "harbour_office" | "museum" | "tower_block");
    if !ordinary || floors < 2 || !matches!(k["category"].as_str().unwrap_or(""), "residential" | "commercial" | "civic") {
        return None;
    }
    let recent = matches!(k["era"].as_str().unwrap_or(""), "modern" | "near_future" | "far_future");
    let masonry = !matches!(k["wall"].as_str().unwrap_or(""), "concrete" | "glass" | "metal" | "timber_glass" | "panel" | "composite");
    let office = k["category"].as_str() != Some("residential") && floors > 2;
    let (pattern, bay) = match (recent, office, masonry) {
        (true, true, false) => (kit::FAR_RIBBON, 1),
        (true, true, true) => (kit::FAR_PUNCHED, 2),
        _ => (kit::FAR_PUNCHED, 1),
    };
    Some((k["floor_h"].as_f64().unwrap_or(3.0) as f32, kit::far_windows(pattern, bay)))
}

/// A tower keeps its shape and its windows in the distance: its body (kit_towers.rs) with the middle of the entity's
/// box over its foot.
fn far_shape(kit: &Value) -> Option<(f32, std::sync::Arc<crate::treegen::Mesh>)> {
    if !matches!(kit["form"].as_str(), Some("skyscraper" | "tower_block" | "green_tower" | "hotel")) {
        return None;
    }
    let spec: super::kit::KitSpec = serde_json::from_value(kit.clone()).ok()?;
    Some((super::kit::building_box(&spec).1, std::sync::Arc::new(super::kit::far_tower(&spec)?)))
}

impl ProxyBox {
    fn of(x: &crate::scene::Entity) -> ProxyBox {
        let k = &x.data["kit"]["b"];
        let roof = k["roof_color"].as_array().and_then(|a| Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32]));
        // (no ridge spans an arena or a hangar: what is that wide shows a low roof from far off)
        let pitched = !matches!(k["roof"].as_str().unwrap_or("flat"), "flat" | "none") && x.scale[0].min(x.scale[2]) < 32.0;
        ProxyBox {
            centre: Vec3::from(x.position),
            size: Vec3::from(x.scale),
            yaw_deg: x.rotation[0],
            wall: x.color,
            roof: if pitched { roof.unwrap_or([0.35, 0.33, 0.32]) } else { [0.42, 0.41, 0.4] },
            pitch_m: if pitched { k["roof_h"].as_f64().unwrap_or(0.0) as f32 } else { 0.0 },
            tower: far_shape(k),
            windows: windows_of(k),
        }
    }
}

/// One simple body with its roof per building, in its colours, relative to `origin`.
pub fn proxy_mesh(origin: Vec3, boxes: &[ProxyBox]) -> crate::treegen::Mesh {
    let mut kb = super::kit::Kb::default();
    for b in boxes {
        let q = glam::Quat::from_rotation_y(b.yaw_deg.to_radians());
        if let Some((cy, m)) = &b.tower {
            let foot = kb.m.vertices.len() as u32;
            let at = b.centre - origin - Vec3::Y * *cy;
            kb.m.vertices.extend(m.vertices.iter().map(|v| {
                let [x, y, z, w] = v.normal.to_le_bytes();
                let n = q * Vec3::new(x as i8 as f32, y as i8 as f32, z as i8 as f32) / 127.0;
                crate::treegen::Vertex { pos: (q * Vec3::from(v.pos) + at).to_array(), normal: crate::treegen::pack_snorm(n) | (w as u32) << 24, ..*v }
            }));
            kb.m.indices.extend(m.indices.iter().map(|i| i + foot));
            continue;
        }
        let ax = [q * Vec3::X, Vec3::Y, q * Vec3::Z];
        // windows, shade and weather darken a wall seen from far off
        let wall = super::kit::Mat { id: super::kit::M_CONCRETE, col: Vec3::from(b.wall) * 0.55, tint: false, layer: 0 };
        let roof = super::kit::Mat::new(super::kit::M_CONCRETE, b.roof.map(|c| c * 0.85));
        let pitch = b.pitch_m.clamp(0.0, b.size.y * 0.6);
        let half = b.size * 0.5;
        let c = b.centre - origin;
        let eaves = half.y - pitch;
        let lid = if pitch > 0.0 { 0.0 } else { 0.25 };
        match b.windows {
            // (measured down from the eaves: how far the box reaches into the ground is not known here)
            Some((floor_h, layer)) if eaves + half.y > 4.0 => kb.windowed(c, ax, half, eaves - lid, floor_h, b.wall, layer),
            _ => kb.obox(c + Vec3::Y * ((eaves - half.y - lid) * 0.5), ax, Vec3::new(half.x, (eaves + half.y - lid) * 0.5, half.z), &wall),
        }
        if pitch > 0.0 {
            // the ridge runs along the longer side
            let (l, w) = if half.x >= half.z { (ax[0] * half.x, ax[2] * half.z) } else { (ax[2] * half.z, ax[0] * half.x) };
            let e = c + Vec3::Y * eaves;
            let top = e + Vec3::Y * pitch;
            for s in [1.0f32, -1.0] {
                let n = (w * s / w.length() * pitch + Vec3::Y * w.length()).normalize();
                kb.quad_uv([e - l + w * s, e + l + w * s, top + l, top - l], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], n, &roof, [1.0; 4]);
                let g = l * s;
                kb.quad_uv([e + g - w, e + g + w, top + g, top + g], [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], g.normalize(), &wall, [1.0; 4]);
            }
        } else {
            kb.obox(c + Vec3::Y * (half.y - lid * 0.5), ax, Vec3::new(half.x, lid * 0.5, half.z), &roof);
        }
    }
    kb.m
}

fn update(e: &mut Engine) {
    let generation = agent::plans_generation();
    let mut st_guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = st_guard.get_or_insert_with(State::default);
    let s = settings(st);
    if !s.enabled {
        if st.indexed || !st.interiors.is_empty() {
            reset(e, st);
        }
        st.last = json!({"enabled": false});
        return;
    }
    if !st.indexed || st.generation != generation {
        st.generation = generation;
        index(e, st, &s);
    }
    let p = e.player_local();
    let me = Vec2::new(p.x as f32, p.z as f32);
    // blocks: cluster or not. Buildings are put away by world streaming some way out, so their stand-ins take over
    // before that, or the town would end at the streaming radius
    let mut s = s;
    if e.settings.world_streaming {
        s.cluster_m = s.cluster_m.min((e.world.effective_radius as f32 * 0.85).max(s.near_m + 100.0));
    }
    let arrived = std::mem::replace(&mut st.cells_seen, e.world.stats.cells_loaded) != e.world.stats.cells_loaded;
    let mut hide: HashMap<u32, bool> = HashMap::new();
    let mut tiers: BTreeMap<String, u32> = BTreeMap::new();
    for b in st.blocks.iter_mut() {
        // the nearest point of the block decides
        let half = s.block_m * 0.5;
        let d = Vec2::new((me.x - b.centre.x).abs() - half, (me.y - b.centre.y).abs() - half).max(Vec2::ZERO).length();
        let t = tier_for(d, &s);
        *tiers.entry(format!("{t:?}").to_lowercase()).or_default() += 1;
        // a block without a proxy (props only) is never clustered: its props are small enough to keep
        let want = t == Tier::Cluster && b.proxy.is_some();
        if want != b.clustered || (want && arrived) {
            b.clustered = want;
            for id in &b.ids {
                hide.insert(*id, want);
            }
            if let Some(px) = b.proxy {
                hide.insert(px, !want);
            }
        }
    }
    // interiors
    let mut cands: Vec<((String, usize), f32)> = vec![];
    let mut sites: HashMap<(String, usize), Site> = HashMap::new();
    for (plan, b) in agent::sites_near(me, s.near_m * 1.25) {
        let k = (plan, b.id);
        if !st.shells.contains_key(&k) || !has_interior(&b) {
            continue;
        }
        cands.push((k.clone(), reach(&b, me)));
        sites.insert(k, b);
    }
    let want: Vec<(String, usize)> = pick_interiors(&cands, &s);
    let dist: HashMap<(String, usize), f32> = cands.iter().cloned().collect();
    // unload what is no longer wanted (with some slack so the edge does not flicker), or over budget
    let mut gone: HashSet<u32> = HashSet::new();
    let loaded: Vec<(String, usize)> = st.interiors.keys().cloned().collect();
    for k in loaded {
        let d = dist.get(&k).copied().unwrap_or(f32::MAX);
        // (one that is clearly nearer needs the place: the player may be at its door)
        let nearer = want.iter().any(|w| !st.interiors.contains_key(w) && dist.get(w).is_some_and(|x| x + 8.0 < d));
        let keep = want.contains(&k) || (d <= s.near_m * 1.2 && st.interiors.len() <= s.max_interiors && !nearer);
        if !keep {
            let it = st.interiors.remove(&k).unwrap();
            gone.extend(it.job.into_iter().flat_map(|j| j.ids));
            gone.extend(it.ids);
            if let Some(sh) = it.shell.filter(|_| it.shell_open) {
                hide.insert(sh, false);
                if it.shell_collider {
                    e.scripts.ctx.borrow_mut().entities.iter_mut().filter(|x| x.id == sh).for_each(|x| x.collider = true);
                }
            }
        }
    }
    remove(e, &gone);
    if !gone.is_empty() {
        e.gc_generated_meshes();
    }
    let storey = |b: &Site| (b.floors > STOREYS_AT_ONCE).then(|| ((p.y as f32 + 0.3 - b.floor_y) / b.floor_height_m.max(2.0)).floor().clamp(0.0, b.floors as f32 - 1.0) as u32);
    for k in &want {
        let Some(site) = sites.get(k) else { continue };
        let level = storey(site);
        if let Some(it) = st.interiors.get_mut(k) {
            // up or down the stairs: furnish round the storey the player is on now
            if it.level != level && it.job.is_none() && !it.ids.is_empty() {
                it.job = agent::draw_interior(e, &k.0, site, level).ok().map(|rx| Job { level, rx, drawn: None, ids: vec![], rooms: vec![] });
            }
            continue;
        }
        if st.interiors.len() >= s.max_interiors {
            continue;
        }
        let job = agent::draw_interior(e, &k.0, site, level).ok().map(|rx| Job { level, rx, drawn: None, ids: vec![], rooms: vec![] });
        let shell = st.shells.get(k).copied();
        let col = shell.and_then(|sh| e.scripts.ctx.borrow().entities.iter().find(|x| x.id == sh).map(|x| x.collider)).unwrap_or(false);
        st.interiors.insert(k.clone(), Interior { ids: vec![], rooms: vec![], level, job, shell, shell_open: false, shell_hidden: false, shell_collider: col });
    }
    // at the door already (set down there, or a very quick walker): the rooms cannot wait
    let at_door = |k: &(String, usize)| sites.get(k).is_some_and(|b| b.obb.grow(0.5).contains(me) || reach(b, me) <= s.enter_m);
    let empty: HashSet<(String, usize)> = st.interiors.iter().filter(|(k, it)| it.ids.is_empty() && it.job.is_some() && at_door(k)).map(|(k, _)| k.clone()).collect();
    if !empty.is_empty() {
        deliver(e, st, |k| empty.contains(k));
    }
    // shells open when the player is at the door or inside
    let mut open_now = 0;
    let mut collider_off: Vec<u32> = vec![];
    let mut collider_on: Vec<u32> = vec![];
    // someone in a terminal looks along its piers, and out of a pier into the terminal: their shells must not stand in
    // the way
    let within: HashSet<String> = st.interiors.iter().filter(|(_, it)| !it.ids.is_empty()).filter_map(|(k, _)| sites.get(k).filter(|b| super::terminal::plans(&b.building) && b.obb.contains(me)).map(|_| k.0.clone())).collect();
    for (k, it) in st.interiors.iter_mut() {
        let Some(site) = sites.get(k) else { continue };
        let linked = super::terminal::plans(&site.building) && within.contains(&k.0);
        // (a building whose rooms could not be planned stays shut)
        let inside = !it.ids.is_empty() && (site.obb.grow(0.5).contains(me) || tier_for(reach(site, me), &s) == Tier::Inside || linked);
        // (the modelled front stays drawn until the doorway: it is what the player is looking at)
        // (from the street it hides the bare outside of the rooms, also from someone brushing along its wall)
        let hidden = inside && (site.obb.grow(-0.1).contains(me) || Vec2::from(site.door).distance(me) < DOORWAY_M || linked);
        if let Some(sh) = it.shell {
            if hidden != it.shell_hidden {
                it.shell_hidden = hidden;
                hide.insert(sh, hidden);
                hide.extend(it.rooms.iter().map(|id| (*id, !hidden)));
            }
            if inside != it.shell_open {
                it.shell_open = inside;
                if it.shell_collider {
                    if inside { collider_off.push(sh) } else { collider_on.push(sh) }
                }
            }
        }
        open_now += it.shell_open as u32;
    }
    if !hide.is_empty() || !collider_off.is_empty() || !collider_on.is_empty() {
        let mut c = e.scripts.ctx.borrow_mut();
        for x in c.entities.iter_mut() {
            if let Some(h) = hide.get(&x.id) {
                x.hidden = *h;
            }
            if collider_off.contains(&x.id) {
                x.collider = false;
            }
            if collider_on.contains(&x.id) {
                x.collider = true;
            }
        }
    }
    let c = e.scripts.ctx.borrow();
    let hidden = c.entities.iter().filter(|x| x.hidden).count();
    st.last = json!({
        "enabled": true,
        "blocks_by_tier": tiers,
        "clustered_blocks": st.blocks.iter().filter(|b| b.clustered).count(),
        "blocks": st.blocks.len(),
        "proxies": st.blocks.iter().filter(|b| b.proxy.is_some()).count(),
        "interiors": st.interiors.iter().map(|(k, it)| json!({"plan": k.0, "building": k.1, "entities": it.ids.len(), "arriving": it.job.is_some(), "storey": it.level, "open": it.shell_open, "distance_m": dist.get(k).map(|d| (d * 10.0).round() / 10.0)})).collect::<Vec<_>>(),
        "shells_open": open_now,
        "entities": {"total": c.entities.len(), "hidden": hidden, "drawn_max": c.entities.len() - hidden, "render_cap": e.settings.entity_budget},
    });
}

/// The `city_lod` tool: read or change the distance tiers; returns what is loaded.
pub fn city_lod(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let changed = with(|st| {
        let mut s = settings(st);
        let before = format!("{s:?}");
        let f = |k: &str| p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        if let Some(v) = f("near_m") {
            s.near_m = v.max(0.0);
        }
        if let Some(v) = f("facade_m") {
            s.facade_m = v.max(0.0);
        }
        if let Some(v) = f("cluster_m") {
            s.cluster_m = v.max(0.0);
        }
        if let Some(v) = f("enter_m") {
            s.enter_m = v.max(0.0);
        }
        if let Some(v) = p.get("max_interiors").and_then(|v| v.as_u64()) {
            s.max_interiors = v.min(16) as usize;
        }
        if let Some(v) = p.get("enabled").and_then(|v| v.as_bool()) {
            s.enabled = v;
        }
        if s.facade_m < s.near_m || s.cluster_m < s.facade_m {
            return Err(format!("distances must grow: near_m ({}) <= facade_m ({}) <= cluster_m ({})", s.near_m, s.facade_m, s.cluster_m));
        }
        let ch = format!("{s:?}") != before;
        st.settings = Some(s);
        if ch {
            st.indexed = false;
        }
        Ok(ch)
    })?;
    if changed {
        // rebuild at once with the new settings
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = g.get_or_insert_with(State::default);
        reset(e, st);
        drop(g);
    }
    update(e);
    with(|st| Ok(json!({"settings": settings(st), "changed": changed, "loaded": st.last})))
}
