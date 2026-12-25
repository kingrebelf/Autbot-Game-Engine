//! Explosions at work: the front of a blast spreads over the frames that follow, and what it reaches is pushed,
//! damaged and broken, nearest first (blast.rs has the physics of the wave).

use super::blast::{self, Block, Push};
use super::material::{self, BreakMat};
use super::{block_of, centre, live, size_of, threshold};
use crate::engine::Engine;
use crate::ragdoll;
use glam::DVec3;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Most things looked at, and most broken or thrown, in one frame.
const LOOK: usize = 500;
const WORK: usize = 40;
/// Milliseconds of a frame a blast may take before it leaves the rest to the next.
const FRAME_MS: f32 = 3.0;
/// Shells whose windows are redrawn as broken in one frame (each is a mesh).
const PANES: usize = 4;
/// Frames a building may take to be cut up on another thread before the blast cuts it itself.
const PATIENCE: u32 = 120;
const MAX_REACH: f64 = 600.0;
const MAX_BLOCKS: usize = 1500;

enum Target {
    Entity(u32),
    Vehicle(u32),
    Tree(Box<crate::destruction::Found>),
    Person(u32),
}

pub struct Blast {
    /// body the site frame belongs to
    body: usize,
    at: DVec3,
    /// kg of TNT as the wave sees it (a charge on the ground counts 1.8 times)
    w: f64,
    p0: f64,
    /// how far the front is
    r: f64,
    reach: f64,
    targets: Vec<(f64, Target)>,
    next: usize,
    blocks: Vec<Block>,
    /// hurt people (a weapon's own rules have done it already)
    hurt: bool,
    panes: Vec<u32>,
    /// buildings it opens, but that are still being cut up on another thread, and how many frames that has taken
    waits: Vec<(u32, u32)>,
    /// trees within this many metres are still to be looked up
    woods: Option<f64>,
}

/// Distance (m) at which a target takes at least `energy` J: area m^2, mass kg.
pub fn radius_for(w: f64, p0: f64, area: f64, mass: f64, energy: f64) -> f64 {
    let (mut a, mut b) = (0.05f64, 5.0e4f64);
    if blast::push(w, a, p0, area, mass, 1.0).energy < energy {
        return 0.0;
    }
    for _ in 0..50 {
        let m = (a * b).sqrt();
        if blast::push(w, m, p0, area, mass, 1.0).energy >= energy { a = m } else { b = m }
    }
    a
}

/// A square metre of 6 mm window glass: mass and the energy that breaks it.
fn pane() -> (f64, f64) {
    let g = material::mat("glass").unwrap();
    (g.density * 0.006, g.toughness * 0.006)
}

/// A bay of wall, 4 x 3 m: mass and the energy that breaches it.
fn bay(m: &BreakMat, thick: f64) -> (f64, f64) {
    (m.density * thick * 12.0, m.toughness * thick * 2.0)
}

/// Where windows break, a brick wall is breached, and people die (m).
pub fn radii(w: f64, p0: f64) -> [f64; 3] {
    let (gm, ge) = pane();
    let (bm, be) = bay(material::mat("brick").unwrap(), 0.3);
    [radius_for(w, p0, 1.0, gm, ge), radius_for(w, p0, 12.0, bm, be), blast::radius_of(w, 250_000.0, p0)]
}

fn pressure(e: &Engine, b: usize) -> f64 {
    // (with no air there is only the charge's own gas, thinning out fast)
    blast::ATM * (e.cosmos.bodies[b].def.atmosphere as f64).max(0.01)
}

/// Set off `kg` of TNT at `at` (site frame of the body the player is on). Returns (reach, targets).
pub fn start(e: &mut Engine, at: DVec3, kg: f64, limit: Option<f64>, hurt: bool) -> (f64, usize) {
    let fb = e.frame_body;
    let p0 = pressure(e, fb);
    let ground = e.ground(at.x as f32, at.z as f32) as f64;
    let w = if at.y - ground < 1.5 * kg.cbrt() { kg * 1.8 } else { kg };
    let reach = limit.unwrap_or(f64::MAX).min((radii(w, p0)[0] * 1.05).max(3.0)).min(MAX_REACH);
    super::wake_near(e, at, reach.min(60.0));
    let mut targets: Vec<(f64, Target)> = vec![];
    let mut blocks: Vec<(f64, Block)> = vec![];
    {
        let list: Vec<(u32, DVec3, f64, bool)> = {
            let c = e.scripts.ctx.borrow();
            c.entities
                .iter()
                .filter_map(|x| {
                    let r = size_of(x).length() * 0.5;
                    let (dx, dz) = (x.position[0] as f64 - at.x, x.position[2] as f64 - at.z);
                    let fence = x.data.get("kit").is_some_and(|k| k.get("f").is_some());
                    let slack = if fence { 150.0 } else { 0.0 };
                    if dx.abs() > reach + r + slack || dz.abs() > reach + r + slack || e.body_or_home(&x.body) != fb || x.mesh.starts_with("tree:") {
                        return None;
                    }
                    let shell = x.data.get("kit").is_some_and(|k| k.get("b").is_some());
                    if x.hidden && !shell || x.tags.iter().any(|t| t == crate::character::BODY_TAG || t == "lod_proxy") {
                        return None;
                    }
                    let c = centre(e, x);
                    let b = block_of(x, c);
                    if x.collider && !x.dynamic && !fence && b.half.max_element() > 0.5 {
                        blocks.push((b.nearest(at).distance(at), b));
                    }
                    let d = if fence { fence_nearest(e, x, at).map(|p| p.distance(at)).unwrap_or(f64::MAX) } else { b.nearest(at).distance(at) };
                    (d <= reach).then_some((x.id, c, d, x.dynamic))
                })
                .collect()
        };
        targets.extend(list.into_iter().map(|(id, _, d, _)| (d, Target::Entity(id))));
    }
    blocks.sort_by(|a, b| a.0.total_cmp(&b.0));
    blocks.truncate(MAX_BLOCKS);
    let mut woods = None;
    if e.destroy.cfg.trees && e.destroy.cfg.causes.iter().any(|c| c == "blast") {
        // the thinnest trunk worth looking for snaps at about this distance
        woods = Some(reach.min(radius_for(w, p0, 4.0, 60.0, 300.0)).min(150.0));
    }
    for v in e.vehicles.list.iter().filter(|v| v.body == fb) {
        let d = v.sim.com.distance(at);
        if d < reach.min(120.0) {
            targets.push((d, Target::Vehicle(v.id)));
        }
    }
    let site = e.site();
    let me = ragdoll::player_key(e);
    let feet = site.to_local(e.player.pos);
    if feet.distance(at) < reach.min(120.0) {
        targets.push((feet.distance(at), Target::Person(me)));
    }
    // (a model whose skeleton nobody has looked at yet may be a person: the rag doll finds out)
    for (id, inst) in e.anims.inst.iter() {
        if *id == me || e.anims.ik.rigs.get(&inst.mesh).is_some_and(|r| !r.map.is_humanoid()) {
            continue;
        }
        if let Some(x) = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == *id && e.body_or_home(&x.body) == fb) {
            let d = centre(e, x).distance(at);
            if d < reach.min(120.0) {
                targets.push((d, Target::Person(*id)));
            }
        }
    }
    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
    // (the walls it will breach: the buildings are taken apart on other threads while the front is on its way)
    let near = radii(w, p0)[1] * 1.3;
    for (d, t) in &targets {
        if *d > near {
            break;
        }
        if let Target::Entity(id) = t
            && let Some(s) = shell_of(e, *id)
        {
            super::building::cut_soon(&s);
        }
    }
    let n = targets.len();
    e.breakables.blasts.push(Blast { body: fb, at, w, p0, r: 0.0, reach, targets, next: 0, blocks: blocks.into_iter().map(|b| b.1).collect(), hurt, panes: vec![], waits: vec![], woods });
    (reach, n)
}

/// What a building that is still whole was built from.
fn shell_of(e: &Engine, id: u32) -> Option<crate::architect::kit::KitSpec> {
    let c = e.scripts.ctx.borrow();
    let x = c.entities.iter().find(|x| x.id == id)?;
    serde_json::from_value(x.data.get("kit")?.get("b")?.clone()).ok()
}

/// The point of a fence (drawn in metres about its entity) nearest to `p`.
fn fence_nearest(e: &Engine, x: &crate::scene::Entity, p: DVec3) -> Option<DVec3> {
    let (v, _) = e.renderer.entity_mesh_data(&x.mesh)?;
    let (c, q) = (centre(e, x), x.rotation_quat().as_dquat());
    let l = q.inverse() * (p - c);
    v.iter().map(|v| DVec3::new(v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64)).min_by(|a, b| a.distance_squared(l).total_cmp(&b.distance_squared(l))).map(|n| c + q * n)
}

/// Is there a hill between two points (site frame)?
fn behind_ground(e: &Engine, a: DVec3, b: DVec3) -> bool {
    if a.distance(b) < 6.0 {
        return false;
    }
    (1..6).any(|k| {
        let p = a.lerp(b, k as f64 / 6.0);
        e.ground(p.x as f32, p.z as f32) as f64 > p.y + 0.4
    })
}

impl Blast {
    fn shield(&self, e: &Engine, to: DVec3, skip: u32) -> f64 {
        let s = blast::shielding(self.at, to, &self.blocks, skip);
        if behind_ground(e, self.at + DVec3::Y * 0.5, to + DVec3::Y * 0.5) { s * blast::SHADOW } else { s }
    }
    fn push(&self, r: f64, area: f64, m: f64, s: f64) -> Push {
        blast::push(self.w, r, self.p0, area, m, s)
    }
}

pub fn tick(e: &mut Engine, dt: f64) {
    if e.breakables.blasts.is_empty() {
        return;
    }
    let mut list = std::mem::take(&mut e.breakables.blasts);
    let mut work = WORK;
    let mut looks = LOOK;
    // (the rest waits for the next frame: a blast that is a frame late looks the same, a hitch does not)
    let t0 = std::time::Instant::now();
    let slow = || t0.elapsed().as_secs_f32() * 1000.0 > FRAME_MS;
    for b in &mut list {
        // the front slows as it spreads; a frame is long, so it is walked in steps
        let mut left = dt;
        while left > 0.0 && b.r < b.reach {
            let h = left.min(0.002);
            b.r += blast::front_speed(blast::overpressure(b.w, b.r.max(0.3), b.p0), b.p0) * h;
            left -= h;
        }
        if e.frame_body != b.body {
            (b.woods, b.waits) = (None, vec![]);
        }
        // the trees: the land may still have to be worked out, on other threads
        let site = e.sites[b.body];
        if let Some(r) = b.woods
            && crate::destruction::trees_soon(e, site.to_body(b.at), r)
        {
            b.woods = None;
            let c = site.to_body(b.at);
            for f in crate::destruction::find_trees(e, c, r, 500) {
                b.targets.push((f.dist.max((f.pos - c).length() - f.height as f64 * 0.5), Target::Tree(Box::new(f))));
            }
            b.targets[b.next..].sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        // buildings that were being cut up when the front came
        for (id, n) in std::mem::take(&mut b.waits) {
            if slow() {
                b.waits.push((id, n));
            } else if n >= PATIENCE || shell_of(e, id).is_none_or(|s| super::building::cut_soon(&s)) {
                entity(e, b, id, true);
            } else {
                b.waits.push((id, n + 1));
            }
        }
        while work > 0 && looks > 0 && !slow() && b.next < b.targets.len() && b.targets[b.next].0 <= b.r {
            looks -= 1;
            let (d, t) = std::mem::replace(&mut b.targets[b.next], (0.0, Target::Entity(0)));
            b.next += 1;
            if e.frame_body != b.body {
                continue;
            }
            let did = match t {
                Target::Entity(id) => entity(e, b, id, false),
                Target::Vehicle(id) => vehicle(e, b, id),
                Target::Tree(f) => tree(e, b, &f, d),
                Target::Person(id) => person(e, b, id),
            };
            work -= did as usize;
        }
        for _ in 0..PANES {
            if slow() {
                break;
            }
            let Some(id) = b.panes.pop() else { break };
            blow_windows(e, id);
        }
    }
    list.retain(|b| b.next < b.targets.len() || !b.panes.is_empty() || !b.waits.is_empty() || b.woods.is_some());
    list.append(&mut e.breakables.blasts);
    e.breakables.blasts = list;
}

/// `now`: do not wait for a building to be cut up.
fn entity(e: &mut Engine, b: &mut Blast, id: u32, now: bool) -> bool {
    let Some(x) = live(e, id) else { return false };
    let c = centre(e, &x);
    let block = block_of(&x, c);
    let fence = x.data.get("kit").is_some_and(|k| k.get("f").is_some());
    let near = if fence { fence_nearest(e, &x, b.at).unwrap_or(c) } else { block.nearest(b.at) };
    let r = near.distance(b.at).max(0.1);
    let dir = (if fence { near } else { c } - b.at).normalize_or(DVec3::Y);
    let spec = material::derive(&x).filter(|s| super::allowed(e, s) && e.destroy.cfg.causes.iter().any(|c| c == "blast"));
    // (cheap way out: with nothing in between it would not even be scratched)
    let area = if fence { 0.5 } else { block.seen_area(dir) };
    let (area, mass) = match &spec {
        Some(s) if s.shell => (12.0, bay(s.mat, s.energy / (s.mat.toughness * 2.0)).0),
        // a big wall gives way a bay at a time
        Some(s) if area > 12.0 => (12.0, s.mass * 12.0 / area),
        Some(s) => (area, s.mass),
        None => (area, crate::physics::mass_props(&x).mass),
    };
    let open = b.push(r, area, mass, 1.0);
    let need = spec.as_ref().map(|s| threshold(e, s)).unwrap_or(f64::MAX);
    let glazed = spec.is_some() && x.data.get("kit").is_some_and(|k| (k.get("b").is_some() || k.get("c").is_some()) && k.get("blown").is_none());
    let (gm, ge) = pane();
    let pane_need = ge * e.destroy.cfg.building_effort.max(0.01) as f64;
    let pane_open = glazed && b.push(r, 1.0, gm, 1.0).energy >= pane_need;
    if open.energy < need * 0.05 && !pane_open && !(x.dynamic && open.impulse / mass > 0.1) {
        return false;
    }
    let s = b.shield(e, near, id);
    let p = b.push(r, area, mass, s);
    if spec.is_some() && p.energy >= need * 0.05 {
        let shell = spec.as_ref().is_some_and(|s| s.shell);
        if shell && !now && p.energy >= need * 0.5 && shell_of(e, id).is_some_and(|s| !super::building::cut_soon(&s)) {
            b.waits.push((id, 0));
            return false;
        }
        if super::strike(e, id, p.energy, near, dir * p.impulse, "blast") {
            b.blocks.retain(|x| x.id != id);
            if shell && let Some(parts) = e.breakables.records.get(&id).map(|r| r.parts.clone()) {
                let ids: HashSet<u32> = parts.into_iter().collect();
                let c = e.scripts.ctx.borrow();
                for x in c.entities.iter().filter(|x| ids.contains(&x.id)) {
                    let k = block_of(x, centre(e, x));
                    let d = k.nearest(b.at).distance(b.at);
                    if x.collider {
                        b.blocks.push(k);
                    }
                    if d <= b.reach {
                        b.targets.push((d, Target::Entity(x.id)));
                    }
                }
                drop(c);
                b.targets[b.next..].sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            return true;
        }
    }
    if pane_open && b.push(r, 1.0, gm, s).energy >= pane_need {
        b.panes.push(id);
    }
    if x.dynamic {
        let j = (dir + DVec3::Y * 0.15).normalize() * p.impulse.min(mass * 60.0);
        if j.length() / mass > 0.05 {
            e.breakables.kicks.push((id, j, near, 0));
            return true;
        }
    }
    false
}

/// The glass of a building, or of a part of one, is out.
fn blow_windows(e: &mut Engine, id: u32) {
    let Some(x) = live(e, id) else { return };
    if x.data.get("kit").is_none_or(|k| k.get("blown").is_some()) {
        return;
    }
    let mut d = x.data.clone();
    d["kit"]["blown"] = json!(true);
    let name = format!("{}:blown", x.mesh);
    if !e.renderer.ent_meshes.contains_key(&name) {
        let glass = |v: &crate::treegen::Vertex| v.flags & 255 == crate::architect::kit::M_FACADE || v.flags & 255 == crate::architect::kit::M_GLASS && (v.flags >> 20) & 255 != 255;
        if e.renderer.entity_mesh_data(&x.mesh).is_some_and(|(v, _)| !v.iter().any(glass)) {
            return;
        }
        let Some(m) = super::mesh_from_data(&d) else { return };
        e.add_generated_meshes(&[(name.clone(), m)]);
    }
    if x.data.get("part_of").is_none() {
        super::remember(e, &x, "windows", "blast", vec![]);
    }
    {
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(y) = c.entities.iter_mut().find(|y| y.id == id) {
            y.mesh = name;
            y.data = d;
        }
    }
    let at = centre(e, &x);
    let t = e.time;
    e.agent.emit(t, "windows_broken", json!({"id": id, "name": x.name, "position": super::round2(at), "cause": "blast"}));
}

/// Give the nodes of a soft body the speed `dv` on the whole, away from `at` (`r` metres from its middle): each
/// takes the wave at its own distance, so the near side is thrown harder, which turns it and dents it.
pub fn throw_nodes(x: &[DVec3], v: &mut [DVec3], m: &[f64], inv_m: &[f64], at: DVec3, r: f64, dv: f64) {
    let w: Vec<f64> = x.iter().map(|x| (r / x.distance(at).max(0.4)).clamp(0.2, 4.0).powi(2)).collect();
    let (sum, mass) = w.iter().zip(m).fold((0.0, 0.0), |(s, t), (w, m)| (s + w * m, t + m));
    for i in 0..x.len() {
        // (a fixed node has no inverse mass)
        if inv_m[i] > 0.0 {
            v[i] += (x[i] - at).normalize_or(DVec3::Y) * (dv * mass * w[i] / sum.max(1e-6)).min(60.0);
        }
    }
}

fn vehicle(e: &mut Engine, b: &Blast, id: u32) -> bool {
    use crate::vehicle::levels::Level;
    let Some(v) = e.vehicles.get(id) else { return false };
    let com = v.sim.com;
    let s = b.shield(e, com, 0);
    let now = e.time;
    let Some(v) = e.vehicles.get_mut(id) else { return false };
    let size = (v.lv.shape.hi - v.lv.shape.lo).abs();
    let mass = v.lv.shape.mass.max(50.0);
    // the side of the car, roughly, whichever way it faces
    let area = (size.x * size.y + size.y * size.z + size.x * size.z) / 2.5;
    let r = com.distance(b.at).max(0.5);
    let p = b.push(r, area.max(0.5), mass, s);
    let dv = p.impulse.min(mass * 60.0) / mass;
    if dv < 0.05 {
        return false;
    }
    let dir = (com - b.at).normalize_or(DVec3::Y);
    match v.lv.level {
        Level::Full => {
            throw_nodes(&v.sim.x, &mut v.sim.v, &v.sim.m, &v.sim.inv_m, b.at, r, dv);
        }
        _ => {
            if let Some(rb) = v.lv.rigid.as_mut() {
                rb.v += dir * dv;
                // pushed low on the near side
                rb.w += (DVec3::NEG_Y * 0.3).cross(dir * dv) / (size.length_squared() / 12.0).max(0.3);
            }
        }
    }
    // (a contact: the levels policy runs it as a soft body from here on)
    v.lv.last_contact = now;
    e.agent.emit(now, "vehicle_blasted", json!({"id": id, "speed_ms": (dv * 10.0).round() / 10.0, "overpressure_kpa": (p.pressure / 100.0).round() / 10.0}));
    true
}

fn tree(e: &mut Engine, b: &Blast, f: &crate::destruction::Found, d: f64) -> bool {
    let site = e.site();
    let (h, r) = (f.height as f64, f.trunk_r as f64);
    let mid = site.to_local(f.pos) + DVec3::Y * h * 0.4;
    // the trunk, and a crown that lets two thirds of the wave through
    let area = h * r * 2.0 + 0.03 * h * h;
    let mass = 600.0 * std::f64::consts::PI * r * r * h * 0.5;
    let dist = d.max(1.0);
    if b.push(dist, area, mass, 1.0).energy < 100.0 {
        return false;
    }
    let p = b.push(dist, area, mass, b.shield(e, mid, 0));
    if p.energy < 100.0 {
        return false;
    }
    let dir = f.pos - site.to_body(b.at);
    let _ = crate::destruction::hit_tree(e, f, p.energy as f32, "blast", Some(dir), false);
    true
}

fn person(e: &mut Engine, b: &Blast, id: u32) -> bool {
    let me = ragdoll::player_key(e);
    let site = e.site();
    let feet = if id == me {
        site.to_local(e.player.pos)
    } else {
        let Some(x) = live(e, id) else { return false };
        centre(e, &x)
    };
    let mid = feet + DVec3::Y;
    if id == me && e.vehicles.driving.is_some() {
        return false;
    }
    let r = mid.distance(b.at).max(0.3);
    let s = b.shield(e, mid, id);
    let p = b.push(r, 0.6, 80.0, s);
    let dv = (p.impulse / 80.0).min(18.0);
    let throw = (mid - b.at).normalize_or(DVec3::Y) * dv + DVec3::Y * dv * 0.3;
    let kpa = p.pressure / 1000.0;
    let now = e.time;
    if kpa > 1.0 {
        e.agent.emit(now, "blast_felt", json!({"id": if id == me { json!("player") } else { json!(id) }, "overpressure_kpa": (kpa * 10.0).round() / 10.0, "speed_ms": (dv * 10.0).round() / 10.0}));
    }
    if id == me {
        if dv > 0.2 && matches!(e.player.mode, crate::player::Mode::Walk) {
            let (ex, up, ez) = site.axes_at(e.player.pos);
            e.player.vel += ex * throw.x + up * throw.y + ez * throw.z;
        }
        if dv > 3.5 && e.settings.view == "third" {
            ragdoll::start(e, me, ragdoll::Mode::Full, "explosion", throw, &json!({"get_up": true}));
        }
    } else if dv > 1.5 {
        ragdoll::start(e, id, ragdoll::Mode::Full, "explosion", throw, &json!({"get_up": true}));
    }
    // ears go at 35 kPa, lungs at 100, and few live through 250
    if b.hurt && kpa > 15.0 {
        let target = if id == me { json!("player") } else { json!(id) };
        let _ = crate::gameplay_api::run_op(e, "combat_damage", &json!({"target": target, "amount": (kpa / 2.5).min(500.0), "type": "explosion"}));
    }
    dv > 0.2
}

/// Fireball, smoke, dust and noise.
fn show(e: &mut Engine, at: DVec3, kg: f64) {
    let k = kg.cbrt();
    let p = [at.x, at.y, at.z];
    let s = k.clamp(0.4, 9.0);
    let q = s.sqrt();
    let _ = e.particles.add("explosion", &json!({"size": [1.2 * s, 4.0 * s], "speed": [4.0 * q, 14.0 * q], "radius": 0.5 * s, "light": 12.0 * s}), p, None);
    let g = e.ground(at.x as f32, at.z as f32) as f64;
    if at.y - g < 3.0 * k {
        let _ = e.particles.add("dust", &json!({"burst": 90, "life": [1.5, 4.0], "speed": [3.0 * s.sqrt(), 9.0 * s.sqrt()], "size": [0.6 * s, 2.2 * s], "radius": s}), [at.x, g + 0.3, at.z], None);
    }
    // heard for kilometres; every person around takes notice
    let now = crate::population::now_hours(e);
    e.population.pending.push(crate::population::mind::Stimulus { kind: "explosion".into(), at: [at.x as f32, at.z as f32], time: now, intensity: 1.0, radius: (400.0 * k as f32).clamp(150.0, 3000.0), by: String::new() });
}

/// The `explode` tool.
pub fn tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let at = super::vec3(p, "position")?.ok_or("position is required")?;
    let kg = match (p.get("energy_kg_tnt").and_then(Value::as_f64), p.get("energy_j").and_then(Value::as_f64)) {
        (Some(_), Some(_)) => return Err("give energy_kg_tnt or energy_j, not both".into()),
        (Some(k), None) => k,
        (None, Some(j)) => j / blast::TNT,
        (None, None) => 1.0,
    };
    if !(kg > 0.0 && kg.is_finite()) {
        return Err("the charge must be more than 0".into());
    }
    let (reach, n) = start(e, at, kg, p.get("radius").and_then(Value::as_f64), true);
    if p.get("effects").and_then(Value::as_bool) != Some(false) {
        show(e, at, kg);
    }
    let b = e.breakables.blasts.last().unwrap();
    let (w, p0) = (b.w, b.p0);
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let kpa = |r: f64| r1(blast::overpressure(w, r, p0) / 1000.0);
    let [windows, brick, lethal] = radii(w, p0);
    let t = e.time;
    e.agent.emit(t, "explosion", json!({"position": super::round2(at), "kg_tnt": kg, "radius": r1(reach)}));
    let causes = e.destroy.cfg.causes.iter().any(|c| c == "blast");
    let mut out = json!({
        "kg_tnt": kg, "reach_m": r1(reach), "targets": n,
        "overpressure_kpa": {"at_5m": kpa(5.0), "at_10m": kpa(10.0), "at_25m": kpa(25.0), "at_50m": kpa(50.0), "at_100m": kpa(100.0)},
        "radii_m": {"windows": r1(windows), "brick_walls": r1(brick), "lethal": r1(lethal)},
    });
    if !causes {
        out["note"] = json!(format!("the '{}' destruction profile lets no blast break things: it only pushes", e.destroy.cfg.profile));
    }
    Ok(out)
}
