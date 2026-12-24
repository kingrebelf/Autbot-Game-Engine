//! Transform math and the entity hierarchy (parent/child links).
//!
//! Design: every entity's `position`, `rotation` and `scale` stay WORLD values (site frame of its body), so
//! the renderer, physics, scripts and every older tool keep working unchanged. A child only adds
//! `parent: <id>`. The link keeps the child's transform relative to its parent in [`Links`] (engine state,
//! not saved: it is rebuilt from the world values when a scene loads). Once a frame (and right after every
//! scene-editing tool) [`Links::sync`] looks at what moved:
//!
//! - the parent moved: the child is put back at `parent * local`, so it follows (whoever moved the parent:
//!   `transform_entities`, `update_entity`, a script, physics);
//! - the child moved: its new place becomes its offset (moved relative to where its parent was);
//! - both moved in the same frame: the child's own move is kept and it also follows the parent.
//!
//! Parents are handled before their children, so a whole chain follows in one frame. A child whose parent is
//! gone is given its grandparent (or none), keeping its world transform. Loops are refused by `set_parent`
//! and broken if a scene file contains one.

use crate::scene::Entity;
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};

/// Rotation in the engine's Euler convention (degrees, yaw around Y, pitch around X, roll around Z; YXZ order).
pub fn quat_from_deg(r: [f32; 3]) -> Quat {
    Quat::from_euler(EulerRot::YXZ, r[0].to_radians(), r[1].to_radians(), r[2].to_radians())
}

pub fn deg_from_quat(q: Quat) -> [f32; 3] {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    let clean = |a: f32| {
        let d = a.to_degrees();
        // tidy -0.0 and 1e-5 noise, so numbers that were round stay round in the JSON
        let r = (d * 1.0e4).round() / 1.0e4;
        if r == 0.0 { 0.0 } else { r }
    };
    [clean(y), clean(x), clean(z)]
}

/// An entity's world transform as one matrix.
pub fn matrix(e: &Entity) -> Mat4 {
    Mat4::from_scale_rotation_translation(Vec3::from(e.scale), quat_from_deg(e.rotation), Vec3::from(e.position))
}

/// Write a matrix back into an entity's position/rotation/scale. Shear (a rotated child of a parent scaled
/// unevenly) cannot be stored and is dropped.
pub fn set_matrix(e: &mut Entity, m: Mat4) {
    let (s, r, t) = m.to_scale_rotation_translation();
    if !(s.is_finite() && r.is_finite() && t.is_finite()) {
        return;
    }
    e.position = t.to_array();
    e.rotation = deg_from_quat(r);
    e.scale = s.to_array();
}

/// The bit of an entity the hierarchy watches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub p: [f32; 3],
    pub r: [f32; 3],
    pub s: [f32; 3],
}

impl Trs {
    pub fn of(e: &Entity) -> Trs {
        Trs { p: e.position, r: e.rotation, s: e.scale }
    }
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(Vec3::from(self.s), quat_from_deg(self.r), Vec3::from(self.p))
    }
}

/// What the hierarchy remembers about one child.
#[derive(Clone, Debug)]
struct Link {
    parent: u32,
    local: Mat4,
    child_w: Trs,
    parent_w: Trs,
}

#[derive(Default, Debug)]
pub struct SyncReport {
    /// children moved because their parent moved
    pub moved: Vec<u32>,
    /// children whose parent was deleted: (child, new parent)
    pub reparented: Vec<(u32, u32)>,
    /// links broken because they formed a loop
    pub loops_broken: Vec<u32>,
}

#[derive(Default, Debug)]
pub struct Links {
    cache: HashMap<u32, Link>,
}

impl Links {
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// Forget one child's offset, so the next sync takes its current place relative to its parent as the new one.
    pub fn forget(&mut self, id: u32) {
        self.cache.remove(&id);
    }

    /// Make children follow their parents (see the module docs). Cheap when nothing has a parent.
    pub fn sync(&mut self, ents: &mut [Entity]) -> SyncReport {
        self.sync_with(ents, &|_| false)
    }

    /// The same, with what the world store holds: a child whose parent is unloaded keeps its link and waits.
    pub fn sync_with(&mut self, ents: &mut [Entity], stored: &dyn Fn(u32) -> bool) -> SyncReport {
        let mut rep = SyncReport::default();
        if self.cache.is_empty() && !ents.iter().any(|e| e.parent != 0) {
            return rep;
        }
        let index: HashMap<u32, usize> = ents.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        // parents that are gone: the grandparent (as remembered) takes the child, else nobody
        #[allow(clippy::needless_range_loop)] // (ents[i] is changed inside)
        for i in 0..ents.len() {
            let p = ents[i].parent;
            if p == 0 || (p != ents[i].id && (index.contains_key(&p) || stored(p))) {
                continue;
            }
            let mut np = 0;
            let mut cur = p;
            let mut guard = 0;
            while let Some(l) = self.cache.get(&cur) {
                guard += 1;
                if guard > 10_000 {
                    break;
                }
                if index.contains_key(&l.parent) && l.parent != ents[i].id {
                    np = l.parent;
                    break;
                }
                cur = l.parent;
            }
            if p == ents[i].id {
                np = 0;
            }
            ents[i].parent = np;
            self.cache.remove(&ents[i].id);
            rep.reparented.push((ents[i].id, np));
        }
        // depth of each child; loops are cut
        let mut depth: HashMap<u32, u32> = HashMap::new();
        let ids: Vec<u32> = ents.iter().filter(|e| e.parent != 0).map(|e| e.id).collect();
        for &id in &ids {
            let mut chain = vec![];
            let mut seen = HashSet::new();
            let mut cur = id;
            let mut base = 0;
            loop {
                if let Some(d) = depth.get(&cur) {
                    base = *d;
                    break;
                }
                let Some(par) = index.get(&cur).map(|&i| ents[i].parent) else { break }; // (unloaded)
                if par == 0 {
                    break;
                }
                if !seen.insert(cur) {
                    // a loop: cut the link of the entity that closes it
                    ents[index[&cur]].parent = 0;
                    rep.loops_broken.push(cur);
                    chain.clear();
                    seen.clear();
                    cur = id;
                    continue;
                }
                chain.push(cur);
                cur = par;
            }
            for (k, c) in chain.iter().rev().enumerate() {
                depth.insert(*c, base + k as u32 + 1);
            }
        }
        let mut order: Vec<usize> = ents.iter().enumerate().filter(|(_, e)| e.parent != 0).map(|(i, _)| i).collect();
        order.sort_by_key(|&i| depth.get(&ents[i].id).copied().unwrap_or(0));
        let mut live = HashSet::with_capacity(order.len());
        for i in order {
            let id = ents[i].id;
            let par = ents[i].parent;
            live.insert(id);
            let Some(&pi) = index.get(&par) else { continue };
            let pw = Trs::of(&ents[pi]);
            let cw = Trs::of(&ents[i]);
            let link = match self.cache.get_mut(&id) {
                Some(l) if l.parent == par => l,
                _ => {
                    let local = pw.matrix().inverse() * cw.matrix();
                    self.cache.insert(id, Link { parent: par, local, child_w: cw, parent_w: pw });
                    continue;
                }
            };
            if cw != link.child_w {
                link.local = link.parent_w.matrix().inverse() * cw.matrix();
            }
            if pw != link.parent_w {
                set_matrix(&mut ents[i], pw.matrix() * link.local);
                rep.moved.push(id);
            }
            link.child_w = Trs::of(&ents[i]);
            link.parent_w = pw;
        }
        self.cache.retain(|id, _| live.contains(id));
        rep
    }
}

/// Would making `parent` the parent of `child` close a loop?
pub fn would_loop(ents: &[Entity], child: u32, parent: u32) -> bool {
    if child == parent {
        return true;
    }
    let by: HashMap<u32, u32> = ents.iter().map(|e| (e.id, e.parent)).collect();
    let mut cur = parent;
    let mut steps = 0;
    while cur != 0 && steps <= by.len() {
        if cur == child {
            return true;
        }
        cur = by.get(&cur).copied().unwrap_or(0);
        steps += 1;
    }
    steps > by.len()
}

/// Children of every entity.
pub fn children_map(ents: &[Entity]) -> HashMap<u32, Vec<u32>> {
    let mut m: HashMap<u32, Vec<u32>> = HashMap::new();
    for e in ents.iter().filter(|e| e.parent != 0) {
        m.entry(e.parent).or_default().push(e.id);
    }
    m
}

/// `roots` and everything below them, parents before children, each id once.
pub fn with_descendants(ents: &[Entity], roots: &[u32]) -> Vec<u32> {
    let kids = children_map(ents);
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut stack: Vec<u32> = roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        out.push(id);
        if let Some(k) = kids.get(&id) {
            stack.extend(k.iter().rev());
        }
    }
    out
}

/// The ids in `ids` that have no ancestor in `ids` (moving those moves the rest through the hierarchy).
pub fn top_level(ents: &[Entity], ids: &[u32]) -> Vec<u32> {
    let set: HashSet<u32> = ids.iter().copied().collect();
    let by: HashMap<u32, u32> = ents.iter().map(|e| (e.id, e.parent)).collect();
    ids.iter()
        .copied()
        .filter(|id| {
            let mut cur = by.get(id).copied().unwrap_or(0);
            let mut steps = 0;
            while cur != 0 && steps <= by.len() {
                if set.contains(&cur) {
                    return false;
                }
                cur = by.get(&cur).copied().unwrap_or(0);
                steps += 1;
            }
            true
        })
        .collect()
}

// ------------------------------------------------------------------ transform_entities

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pivot {
    /// centre of the bounding box of the entities' positions
    Center,
    /// every entity around its own origin
    Each,
    Point(Vec3),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Snap {
    /// metres (0 = off)
    pub mv: f32,
    /// degrees (0 = off)
    pub angle: f32,
    /// scale step (0 = off)
    pub scale: f32,
    /// round the resulting positions/angles to the grid instead of the deltas
    pub absolute: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct XformOp {
    pub translate: Vec3,
    /// Euler degrees in the engine convention
    pub rotate: [f32; 3],
    pub scale: Vec3,
    pub pivot: Pivot,
    pub local: bool,
    pub snap: Snap,
}

impl Default for XformOp {
    fn default() -> Self {
        XformOp { translate: Vec3::ZERO, rotate: [0.0; 3], scale: Vec3::ONE, pivot: Pivot::Center, local: false, snap: Snap::default() }
    }
}

pub fn round_to(x: f32, step: f32) -> f32 {
    if step > 0.0 { (x / step).round() * step } else { x }
}

/// Centre of the box around some points.
pub fn center(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in points {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    (lo + hi) * 0.5
}

/// Apply a gizmo-style transform to the entities at `idx`. With `local`, translation and rotation are along
/// each entity's own axes; otherwise along the world axes. Scale multiplies each entity's scale and spreads
/// the entities out from the pivot.
pub fn apply(ents: &mut [Entity], idx: &[usize], op: &XformOp) {
    let mut op = *op;
    if !op.snap.absolute {
        op.translate = Vec3::new(round_to(op.translate.x, op.snap.mv), round_to(op.translate.y, op.snap.mv), round_to(op.translate.z, op.snap.mv));
        for a in op.rotate.iter_mut() {
            *a = round_to(*a, op.snap.angle);
        }
        if op.snap.scale > 0.0 {
            op.scale = Vec3::new(round_to(op.scale.x, op.snap.scale), round_to(op.scale.y, op.snap.scale), round_to(op.scale.z, op.snap.scale));
            op.scale = op.scale.max(Vec3::splat(op.snap.scale));
        }
    }
    let pts: Vec<Vec3> = idx.iter().map(|&i| Vec3::from(ents[i].position)).collect();
    let pc = center(&pts);
    let dq = quat_from_deg(op.rotate);
    for &i in idx {
        let e = &mut ents[i];
        let pos = Vec3::from(e.position);
        let r = quat_from_deg(e.rotation);
        let pivot = match op.pivot {
            Pivot::Center => pc,
            Pivot::Each => pos,
            Pivot::Point(p) => p,
        };
        let off = pos - pivot;
        let (new_pos, new_rot) = if op.local {
            // along the entity's own axes
            let off_l = r.inverse() * off * op.scale;
            let wr = r * dq * r.inverse();
            (pivot + wr * (r * off_l) + r * op.translate, r * dq)
        } else {
            (pivot + dq * (off * op.scale) + op.translate, dq * r)
        };
        let unchanged_rot = op.rotate == [0.0; 3];
        e.position = new_pos.to_array();
        if !unchanged_rot {
            e.rotation = deg_from_quat(new_rot);
        }
        e.scale = (Vec3::from(e.scale) * op.scale).to_array();
        if op.snap.absolute {
            for k in 0..3 {
                e.position[k] = round_to(e.position[k], op.snap.mv);
                e.rotation[k] = round_to(e.rotation[k], op.snap.angle);
                e.scale[k] = round_to(e.scale[k], op.snap.scale);
                if op.snap.scale > 0.0 {
                    e.scale[k] = e.scale[k].max(op.snap.scale);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ duplicate

/// The next free entity id (as `Engine::spawn_entity` picks it).
pub fn next_id(ents: &[Entity], next: u32) -> u32 {
    ents.iter().map(|e| e.id).max().unwrap_or(0).max(next) + 1
}

/// Copy `roots` with everything below them. Copies of children point at the copies of their parents; the
/// copied roots keep the original's parent (they become siblings). Returns (old id, new id) pairs in order.
pub fn duplicate(ents: &mut Vec<Entity>, next: &mut u32, roots: &[u32], offset: Vec3) -> Vec<(u32, u32)> {
    let all = with_descendants(ents, &top_level(ents, roots));
    let index: HashMap<u32, usize> = ents.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut pairs = vec![];
    for old in all {
        let Some(&i) = index.get(&old) else { continue };
        let mut c = ents[i].clone();
        let id = next_id(ents, *next);
        *next = id;
        c.id = id;
        if let Some(np) = map.get(&c.parent) {
            c.parent = *np;
        }
        c.position = (Vec3::from(c.position) + offset).to_array();
        let auto = format!("{}_{}", ents[i].mesh.rsplit(['/', '\\']).next().unwrap_or("entity"), old);
        c.name = if ents[i].name == auto || ents[i].name.is_empty() {
            format!("{}_{}", c.mesh.rsplit(['/', '\\']).next().unwrap_or("entity"), id)
        } else {
            format!("{} copy", ents[i].name.trim_end_matches(" copy"))
        };
        map.insert(old, id);
        pairs.push((old, id));
        ents.push(c);
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ent(id: u32, parent: u32, p: [f32; 3]) -> Entity {
        Entity { id, parent, position: p, ..Default::default() }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn euler_round_trip() {
        for r in [[0.0, 0.0, 0.0], [90.0, 0.0, 0.0], [30.0, 20.0, -10.0], [-170.0, 45.0, 5.0]] {
            let back = deg_from_quat(quat_from_deg(r));
            assert!(quat_from_deg(back).angle_between(quat_from_deg(r)) < 1e-3, "{r:?} -> {back:?}");
        }
    }

    #[test]
    fn children_follow_their_parent() {
        let mut v = vec![ent(1, 0, [10.0, 0.0, 0.0]), ent(2, 1, [12.0, 0.0, 0.0]), ent(3, 2, [12.0, 1.0, 0.0])];
        let mut l = Links::default();
        assert!(l.sync(&mut v).moved.is_empty()); // first sync only records offsets
        // move the parent: child and grandchild follow in the same sync
        v[0].position = [20.0, 5.0, 0.0];
        let r = l.sync(&mut v);
        assert_eq!(r.moved, vec![2, 3]);
        assert!(close(v[1].position, [22.0, 5.0, 0.0]));
        assert!(close(v[2].position, [22.0, 6.0, 0.0]));
        // rotate the parent 90 degrees (yaw): the child swings around it
        v[0].rotation = [90.0, 0.0, 0.0];
        l.sync(&mut v);
        let expect = (Vec3::new(20.0, 5.0, 0.0) + quat_from_deg([90.0, 0.0, 0.0]) * Vec3::new(2.0, 0.0, 0.0)).to_array();
        assert!(close(v[1].position, expect), "{:?} vs {expect:?}", v[1].position);
        assert!((v[1].rotation[0] - 90.0).abs() < 1e-3);
        // scale the parent: offsets scale with it
        v[0].rotation = [0.0; 3];
        l.sync(&mut v);
        v[0].scale = [2.0, 2.0, 2.0];
        l.sync(&mut v);
        assert!(close(v[1].position, [24.0, 5.0, 0.0]), "{:?}", v[1].position);
        assert!(close(v[1].scale, [2.0, 2.0, 2.0]));
    }

    #[test]
    fn moving_a_child_changes_its_offset() {
        let mut v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [1.0, 0.0, 0.0])];
        let mut l = Links::default();
        l.sync(&mut v);
        v[1].position = [3.0, 0.0, 0.0]; // a script moves the child
        assert!(l.sync(&mut v).moved.is_empty());
        v[0].position = [0.0, 0.0, 10.0];
        l.sync(&mut v);
        assert!(close(v[1].position, [3.0, 0.0, 10.0]));
        // both in one frame: the child's own move is kept and it follows too
        v[0].position = [0.0, 0.0, 20.0];
        v[1].position = [4.0, 0.0, 10.0];
        l.sync(&mut v);
        assert!(close(v[1].position, [4.0, 0.0, 20.0]), "{:?}", v[1].position);
    }

    #[test]
    fn deleted_parent_hands_children_to_grandparent() {
        let mut v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [1.0, 0.0, 0.0]), ent(3, 2, [2.0, 0.0, 0.0]), ent(4, 0, [5.0; 3]), ent(5, 4, [6.0; 3])];
        let mut l = Links::default();
        l.sync(&mut v);
        v.retain(|e| e.id != 2 && e.id != 4);
        let r = l.sync(&mut v);
        assert!(r.reparented.contains(&(3, 1)) && r.reparented.contains(&(5, 0)), "{:?}", r.reparented);
        let p3 = v.iter().find(|e| e.id == 3).unwrap();
        assert_eq!(p3.parent, 1);
        assert!(close(p3.position, [2.0, 0.0, 0.0])); // world kept
        v[0].position = [0.0, 1.0, 0.0];
        l.sync(&mut v);
        assert!(close(v.iter().find(|e| e.id == 3).unwrap().position, [2.0, 1.0, 0.0]));
    }

    #[test]
    fn a_child_waits_for_an_unloaded_parent() {
        let mut v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [1.0, 0.0, 0.0]), ent(3, 2, [2.0, 0.0, 0.0])];
        let mut l = Links::default();
        l.sync(&mut v);
        let mut gone = v.remove(0);
        let r = l.sync_with(&mut v, &|id| id == 1);
        assert!(r.reparented.is_empty() && v[0].parent == 1);
        // it comes back somewhere else: the children follow again
        gone.position = [0.0, 5.0, 0.0];
        v.push(gone);
        l.sync(&mut v);
        assert!(close(v[0].position, [1.0, 5.0, 0.0]) && close(v[1].position, [2.0, 5.0, 0.0]), "{v:?}");
    }

    #[test]
    fn loops_are_detected_and_broken() {
        let v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [0.0; 3]), ent(3, 2, [0.0; 3])];
        assert!(would_loop(&v, 1, 3));
        assert!(would_loop(&v, 2, 2));
        assert!(!would_loop(&v, 3, 1));
        assert!(!would_loop(&v, 1, 0));
        // a loop from a hand-written scene file is cut
        let mut bad = vec![ent(1, 3, [0.0; 3]), ent(2, 1, [0.0; 3]), ent(3, 2, [0.0; 3])];
        let r = Links::default().sync(&mut bad);
        assert_eq!(r.loops_broken.len(), 1);
        assert_eq!(bad.iter().filter(|e| e.parent == 0).count(), 1);
        let mut selfp = vec![ent(7, 7, [0.0; 3])];
        Links::default().sync(&mut selfp);
        assert_eq!(selfp[0].parent, 0);
    }

    #[test]
    fn descendants_and_top_level() {
        let v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [0.0; 3]), ent(3, 2, [0.0; 3]), ent(4, 0, [0.0; 3]), ent(5, 1, [0.0; 3])];
        assert_eq!(with_descendants(&v, &[1]), vec![1, 2, 3, 5]);
        assert_eq!(with_descendants(&v, &[3, 1]), vec![3, 1, 2, 5]);
        assert_eq!(top_level(&v, &[3, 1, 4]), vec![1, 4]);
    }

    #[test]
    fn transform_pivots_and_snap() {
        let mut v = vec![ent(1, 0, [0.0, 0.0, 0.0]), ent(2, 0, [4.0, 0.0, 0.0])];
        // rotate 180 around the centre (2,0,0): they swap places
        apply(&mut v, &[0, 1], &XformOp { rotate: [180.0, 0.0, 0.0], ..Default::default() });
        assert!(close(v[0].position, [4.0, 0.0, 0.0]) && close(v[1].position, [0.0, 0.0, 0.0]), "{:?}", v);
        // rotate around each: positions stay
        apply(&mut v, &[0, 1], &XformOp { rotate: [90.0, 0.0, 0.0], pivot: Pivot::Each, ..Default::default() });
        assert!(close(v[0].position, [4.0, 0.0, 0.0]));
        assert!((v[0].rotation[0].abs() - 90.0).abs() < 1e-3, "{:?}", v[0].rotation);
        // scale 2 around a point spreads out from it
        let mut w = vec![ent(1, 0, [1.0, 0.0, 0.0])];
        apply(&mut w, &[0], &XformOp { scale: Vec3::splat(2.0), pivot: Pivot::Point(Vec3::ZERO), ..Default::default() });
        assert!(close(w[0].position, [2.0, 0.0, 0.0]) && close(w[0].scale, [2.0, 2.0, 2.0]));
        // local translate follows the entity's facing: yaw 90 turns local -Z (forward) into -X
        let mut f = vec![Entity { id: 1, rotation: [90.0, 0.0, 0.0], ..Default::default() }];
        apply(&mut f, &[0], &XformOp { translate: Vec3::new(0.0, 0.0, -1.0), local: true, ..Default::default() });
        assert!(close(f[0].position, [-1.0, 0.0, 0.0]), "{:?}", f[0].position);
        // snapped deltas
        let mut s = vec![ent(1, 0, [0.3, 0.0, 0.0])];
        apply(&mut s, &[0], &XformOp { translate: Vec3::new(1.2, 0.0, 0.0), rotate: [37.0, 0.0, 0.0], snap: Snap { mv: 0.5, angle: 15.0, ..Default::default() }, ..Default::default() });
        assert!(close(s[0].position, [1.3, 0.0, 0.0]) && (s[0].rotation[0] - 30.0).abs() < 1e-3, "{:?}", s[0]);
        // snapped to the grid
        apply(&mut s, &[0], &XformOp { snap: Snap { mv: 1.0, angle: 45.0, absolute: true, ..Default::default() }, ..Default::default() });
        assert!(close(s[0].position, [1.0, 0.0, 0.0]) && (s[0].rotation[0] - 45.0).abs() < 1e-3, "{:?}", s[0]);
    }

    #[test]
    fn duplicate_keeps_the_hierarchy() {
        let mut v = vec![ent(1, 0, [0.0; 3]), ent(2, 1, [1.0, 0.0, 0.0]), ent(3, 2, [2.0, 0.0, 0.0]), ent(4, 0, [9.0; 3])];
        v[1].name = "arm".into();
        let mut next = 4;
        let pairs = duplicate(&mut v, &mut next, &[2], Vec3::new(0.0, 0.0, 5.0));
        assert_eq!(pairs, vec![(2, 5), (3, 6)]);
        let c2 = v.iter().find(|e| e.id == 5).unwrap();
        let c3 = v.iter().find(|e| e.id == 6).unwrap();
        assert_eq!(c2.parent, 1, "the copied root stays a sibling");
        assert_eq!(c3.parent, 5, "the copied child points at the copy");
        assert!(close(c3.position, [2.0, 0.0, 5.0]));
        assert_eq!(c2.name, "arm copy");
        assert_eq!(next, 6);
    }
}
