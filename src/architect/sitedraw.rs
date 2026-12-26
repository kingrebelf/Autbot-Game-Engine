//! Draws what a site has and a town does not: paved surfaces with their paint and lights, fences, and the models of
//! `sitekit`. Surfaces are cut into chunks of a few hundred metres, each a mesh in metres that keeps its recipe in
//! `data.kit.ground`, bent to the planet's curve as it is laid.

use super::draw::{fxhash, Painter};
use super::geom;
use super::kit::{self, Kb, Mat, M_COBBLE, M_DIRT, M_GLOW, M_GRASS, M_PAVING};
use super::lettering::{self, Face, Text};
use super::settlement::SettlementPlan;
use super::sitekit::{self, SiteItem};
use super::sites::Object;
use crate::roadnet::draw::M_MARK;
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// Side of a chunk of surface, and the longest straight piece in it (the ground curves away under longer ones).
const CHUNK: f32 = 320.0;
const PIECE: f32 = 48.0;

/// Points kept as whole millimetres: a scene holds many thousands of them.
mod mm {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    fn int(v: f32) -> i64 {
        (v as f64 * 1000.0).round() as i64
    }
    pub mod p3 {
        use super::*;
        pub fn serialize<S: Serializer>(p: &[f32; 3], s: S) -> Result<S::Ok, S::Error> {
            p.map(int).serialize(s)
        }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; 3], D::Error> {
            Ok(<[f64; 3]>::deserialize(d)?.map(|v| (v / 1000.0) as f32))
        }
    }
    pub mod quad {
        use super::*;
        pub fn serialize<S: Serializer, const N: usize>(p: &[[f32; N]; 4], s: S) -> Result<S::Ok, S::Error> {
            p.iter().flatten().map(|v| int(*v)).collect::<Vec<_>>().serialize(s)
        }
        pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<[[f32; N]; 4], D::Error> {
            let v = Vec::<f64>::deserialize(d)?;
            if v.len() != N * 4 {
                return Err(serde::de::Error::custom("a quad has four corners"));
            }
            Ok(std::array::from_fn(|i| std::array::from_fn(|j| (v[i * N + j] / 1000.0) as f32)))
        }
    }
}

/// One chunk of paved ground, in metres from its origin.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceSpec {
    pub quads: Vec<SurfaceQuad>,
    pub lines: Vec<PaintLine>,
    pub texts: Vec<PaintText>,
    pub lights: Vec<GroundLight>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SurfaceQuad {
    pub s: String,
    #[serde(with = "mm::quad")]
    pub p: [[f32; 3]; 4],
    #[serde(with = "mm::quad")]
    pub uv: [[f32; 2]; 4],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PaintLine {
    #[serde(with = "mm::p3")]
    pub a: [f32; 3],
    #[serde(with = "mm::p3")]
    pub b: [f32; 3],
    pub w: f32,
    pub c: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PaintText {
    #[serde(with = "mm::p3")]
    pub at: [f32; 3],
    /// Reading direction (unit, x and z).
    pub dir: [f32; 2],
    pub h: f32,
    pub c: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GroundLight {
    #[serde(with = "mm::p3")]
    pub at: [f32; 3],
    pub c: String,
    /// Post height.
    pub h: f32,
}

pub fn surface_material(s: &str) -> Mat {
    match s {
        "asphalt" => Mat::new(kit::M_ASPHALT, [0.22, 0.22, 0.23]),
        "shoulder" => Mat::new(kit::M_ASPHALT, [0.33, 0.33, 0.33]),
        "rubber" => Mat::new(kit::M_ASPHALT, [0.09, 0.09, 0.09]),
        // six-metre slabs
        "concrete" => Mat::new(M_PAVING, [0.56, 0.55, 0.52]).layer(2),
        "gravel" => Mat::new(M_DIRT, [0.5, 0.47, 0.42]).layer(1 | 4),
        "setts" => Mat::new(M_COBBLE, [0.42, 0.4, 0.38]),
        "stone_paving" => Mat::new(M_PAVING, [0.55, 0.52, 0.47]),
        "grass" => Mat::new(M_GRASS, [0.3, 0.42, 0.2]),
        "ballast" => Mat::new(M_DIRT, [0.4, 0.38, 0.36]).layer(1 | 4),
        _ => Mat::new(M_DIRT, [0.45, 0.38, 0.3]).layer(4),
    }
}

fn paint_color(c: &str) -> [f32; 3] {
    match c {
        "yellow" => [0.82, 0.6, 0.1],
        "red" => [0.62, 0.12, 0.09],
        "black" => [0.05, 0.05, 0.05],
        "blue" => [0.1, 0.25, 0.55],
        _ => [0.82, 0.82, 0.8],
    }
}

fn light_color(c: &str) -> [f32; 3] {
    match c {
        "red" => [1.0, 0.06, 0.03],
        "green" => [0.05, 1.0, 0.35],
        "blue" => [0.08, 0.25, 1.0],
        "amber" => [1.0, 0.6, 0.12],
        _ => [1.0, 0.95, 0.85],
    }
}

/// The mesh of a chunk.
pub fn surface(s: &SurfaceSpec) -> Mesh {
    let mut k = Kb::default();
    for q in &s.quads {
        let m = surface_material(&q.s);
        let p = q.p.map(Vec3::from);
        if q.s == "rubber" {
            // tyre marks fade out to the sides
            let base = surface_material("asphalt").col;
            k.quad_uv_cols(p, q.uv, Vec3::Y, &m, [base, base, m.col, m.col]);
        } else {
            k.quad_uv(p, q.uv, Vec3::Y, &m, [1.0; 4]);
        }
    }
    for l in &s.lines {
        let (a, b) = (Vec3::from(l.a), Vec3::from(l.b));
        let d = Vec3::new(b.x - a.x, 0.0, b.z - a.z).normalize_or(Vec3::X);
        let n = Vec3::new(-d.z, 0.0, d.x) * l.w * 0.5;
        k.quad_uv([a - n, b - n, b + n, a + n], [[a.x, a.z], [b.x, b.z], [b.x, b.z + l.w], [a.x, a.z + l.w]], Vec3::Y, &Mat::new(M_MARK, paint_color(&l.c)), [1.0; 4]);
    }
    for t in &s.texts {
        let up = Vec3::new(t.dir[0], 0.0, t.dir[1]);
        let right = Vec3::new(-t.dir[1], 0.0, t.dir[0]);
        lettering::write(&mut k, Vec3::from(t.at) - up * t.h * 0.5, right, up, &Text::new(&t.text, Face::Sans, t.h), &Mat::new(M_MARK, paint_color(&t.c)));
    }
    for l in &s.lights {
        let p = Vec3::from(l.at);
        let g = Mat::new(M_GLOW, light_color(&l.c)).layer(128 + 64 + 63);
        let r = 0.13;
        if l.h > 0.05 {
            k.aabb(p - Vec3::new(0.05, 0.0, 0.05), p + Vec3::new(0.05, l.h, 0.05), &sitekit::paint([0.7, 0.55, 0.1]));
        }
        k.aabb(p + Vec3::new(-r, l.h, -r), p + Vec3::new(r, l.h + r * 1.6, r), &g);
    }
    k.m
}

/// The mesh, centre and size of a model; the mesh squashed into a unit box.
pub fn object_unit(s: &SiteItem) -> (Mesh, Vec3, Vec3) {
    let mut m = sitekit::build(s);
    if m.vertices.is_empty() {
        return (m, Vec3::ZERO, Vec3::ONE);
    }
    let (lo, hi) = m.bounds();
    let (c, size) = ((lo + hi) * 0.5, (hi - lo).max(Vec3::splat(0.02)));
    for q in &mut m.vertices {
        q.pos = (Vec3::from(q.pos) - c).to_array();
    }
    (kit::unitize(m, size, 0.0), c, size)
}

/// Rebuild from an entity's `data.kit`.
pub fn from_kit(k: &Value) -> Option<Mesh> {
    if let Some(o) = k.get("o") {
        return serde_json::from_value::<SiteItem>(o.clone()).ok().map(|s| object_unit(&s).0);
    }
    k.get("ground").and_then(|s| serde_json::from_value::<SurfaceSpec>(s.clone()).ok()).map(|s| surface(&s))
}

/// Centre and size of the models met so far.
static BOXES: Mutex<Option<HashMap<String, (Vec3, Vec3)>>> = Mutex::new(None);

/// What `Object` becomes with the site's time and place.
pub fn item_of(o: &Object, year: i32, tech: f32, region: &str) -> SiteItem {
    // similar things share a mesh: only a few variants of each
    let variants = match o.kind.as_str() {
        k if k.starts_with("aircraft:") => 6,
        "container_stack" | "crates" | "heap" | "sts_crane" | "portal_crane" | "rtg" => 5,
        k if k.starts_with("ship:") => 16,
        "wagon" => 36,
        "engine" => 4,
        _ => 3,
    };
    SiteItem { kind: o.kind.clone(), size: o.size, colors: o.colors.clone(), text: o.text.clone(), year, tech, region: region.into(), seed: o.seed % variants }
}

/// Mesh name, middle above the foot point and size of a model, making the mesh through `add` if it is new.
pub fn ready(s: &SiteItem, has: impl Fn(&str) -> bool, add: impl FnOnce(String, Mesh)) -> (String, Vec3, Vec3) {
    let name = s.key();
    let known = BOXES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&name).copied());
    if let Some((c, size)) = known && has(&name) {
        return (name, c, size);
    }
    let (m, c, size) = object_unit(s);
    if !has(&name) {
        add(name.clone(), m);
    }
    BOXES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(name.clone(), (c, size));
    (name, c, size)
}

/// Make the model of an item and remember its box, so that `ready` need not: for another thread than the frame's.
pub fn make(s: &SiteItem) -> Mesh {
    let (m, c, size) = object_unit(s);
    BOXES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(s.key(), (c, size));
    m
}

pub(super) fn draw(pt: &mut Painter, plan: &SettlementPlan) {
    let (year, tech, region) = plan.facility.as_ref().map_or((0, 8.0, pt.region.clone()), |f| (f.year, f.technology, f.region.clone()));
    surfaces(pt, plan);
    for f in &plan.fences {
        fence(pt, &f.kind, Vec2::from(f.a), Vec2::from(f.b));
    }
    for (i, o) in plan.objects.iter().enumerate() {
        let item = item_of(o, year, tech, &region);
        let (name, c, size) = pt.model(&item);
        let yaw = o.yaw_deg.to_radians();
        let turned = glam::Quat::from_rotation_y(yaw) * c;
        let boxes = sitekit::solids(&item);
        // one box as big as the model is just a solid entity; others say where they are solid
        let whole = boxes.len() == 1 && (boxes[0].1 * 2.0 - Vec3::from(o.size)).abs().max_element() < 0.05;
        let mut data = json!({"object": o.kind, "n": i, "foot": c, "kit": {"o": item}});
        if !boxes.is_empty() && !whole {
            data["solids"] = json!(boxes.iter().map(|(p, h)| { let p = *p - c; [p.x, p.y, p.z, h.x, h.y, h.z] }).collect::<Vec<_>>());
        }
        if o.mobile {
            data["mobile"] = json!(true);
        }
        if !o.text.is_empty() {
            data["firm"] = json!(o.text);
        }
        let kind = if o.kind.starts_with("aircraft") { "aircraft" } else if o.kind.starts_with("ship:") { "ship" } else { "site_object" };
        pt.put(kind, &name, Vec3::from(o.pos) + turned + Vec3::Y * 0.04, [o.yaw_deg, 0.0, 0.0], size, [1.0; 3], 0.0, !boxes.is_empty(), data);
    }
}

fn surfaces(pt: &mut Painter, plan: &SettlementPlan) {
    if plan.paving.is_empty() && plan.marks.is_empty() && plan.dots.is_empty() {
        return;
    }
    // world-space pieces first, then each to the chunk its middle is in
    let mut chunks: BTreeMap<(i32, i32), SurfaceSpec> = BTreeMap::new();
    let key = |p: Vec2| ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
    let g = pt.e.ground_fn();
    let at = |p: Vec2, up: f32| [p.x, g(p.x, p.y) + up, p.y];
    let mut order: Vec<&super::sites::Paving> = plan.paving.iter().collect();
    order.sort_by_key(|p| p.layer);
    for q in order {
        let c = q.corners.map(Vec2::from);
        // (car parks and yards meet roads, whose verges stand a little proud of the pad)
        let by_road = matches!(q.kind.as_str(), "parking" | "yard" | "forecourt" | "quayside");
        let up = 0.02 + 0.012 * q.layer as f32 + if by_road { 0.05 } else { 0.0 };
        let piece = if by_road { 8.0 } else { PIECE };
        let (la, lb) = (c[0].distance(c[1]).max(c[3].distance(c[2])), c[0].distance(c[3]).max(c[1].distance(c[2])));
        let (na, nb) = ((la / piece).ceil().max(1.0) as i32, (lb / piece).ceil().max(1.0) as i32);
        // a quay is level to its very edge, where the ground under it already falls to the basin
        let level = (q.kind == "quayside").then(|| { let m = (c[0] + c[1] + c[2] + c[3]) * 0.25; g(m.x, m.y) });
        let lay = |p: Vec2, up: f32| [p.x, g(p.x, p.y).max(level.unwrap_or(f32::MIN)) + up, p.y];
        let e = (c[1] - c[0]).normalize_or(Vec2::X);
        let f = Vec2::new(-e.y, e.x);
        let corner = |i: i32, j: i32| { let (s, t) = (i as f32 / na as f32, j as f32 / nb as f32); c[0].lerp(c[1], s).lerp(c[3].lerp(c[2], s), t) };
        // (small pieces only where the ground bends: a level yard is laid in big ones)
        let many = if by_road { 6 } else { 1 };
        for i0 in (0..na).step_by(many) {
            for j0 in (0..nb).step_by(many) {
                let (i1, j1) = ((i0 + many as i32).min(na), (j0 + many as i32).min(nb));
                let h = |i: i32, j: i32| lay(corner(i, j), 0.0)[1];
                let (h00, h10, h11, h01) = (h(i0, j0), h(i1, j0), h(i1, j1), h(i0, j1));
                let flat = many > 1 && (i0..=i1).all(|i| {
                    (j0..=j1).all(|j| {
                        let (s, t) = ((i - i0) as f32 / (i1 - i0) as f32, (j - j0) as f32 / (j1 - j0) as f32);
                        let plane = (h00 * (1.0 - s) + h10 * s) * (1.0 - t) + (h01 * (1.0 - s) + h11 * s) * t;
                        (h(i, j) - plane).abs() < 0.012
                    })
                });
                let cells: Vec<[i32; 4]> = if flat { vec![[i0, j0, i1, j1]] } else { (i0..i1).flat_map(|i| (j0..j1).map(move |j| [i, j, i + 1, j + 1])).collect() };
                for [i, j, k, l] in cells {
                    let p = [corner(i, j), corner(k, j), corner(k, l), corner(i, l)];
                    let mid = (p[0] + p[1] + p[2] + p[3]) * 0.25;
                    chunks.entry(key(mid)).or_default().quads.push(SurfaceQuad { s: q.surface.clone(), p: p.map(|p| lay(p, up)), uv: p.map(|p| [geom::r3((p - c[0]).dot(e)), geom::r3((p - c[0]).dot(f))]) });
                }
            }
        }
    }
    const PAINT: f32 = 0.12;
    for m in &plan.marks {
        let (a, b) = (Vec2::from(m.a), Vec2::from(m.b));
        if !m.text.is_empty() {
            chunks.entry(key(a)).or_default().texts.push(PaintText { at: at(a, PAINT), dir: (b - a).normalize_or(Vec2::X).into(), h: m.w, c: m.color.clone(), text: m.text.clone() });
            continue;
        }
        let len = a.distance(b);
        let (step, on) = if m.dash > 0.0 { (m.dash + m.gap, m.dash) } else { let n = (len / PIECE).ceil().max(1.0); (len / n, len / n) };
        let mut s = 0.0;
        while s < len - 0.02 {
            let (p, q) = (a.lerp(b, s / len), a.lerp(b, ((s + on) / len).min(1.0)));
            chunks.entry(key((p + q) * 0.5)).or_default().lines.push(PaintLine { a: at(p, PAINT), b: at(q, PAINT), w: m.w, c: m.color.clone() });
            s += step.max(0.05);
        }
    }
    for d in &plan.dots {
        let p = Vec2::from(d.p);
        chunks.entry(key(p)).or_default().lights.push(GroundLight { at: at(p, 0.05), c: d.color.clone(), h: d.h });
    }
    drop(g);
    for (k, mut s) in chunks {
        let o = Vec2::new((k.0 as f32 + 0.5) * CHUNK, (k.1 as f32 + 0.5) * CHUNK);
        let origin = Vec3::new(o.x, pt.e.ground(o.x, o.y), o.y);
        let to = pt.local_frame(origin);
        let bend = |p: &mut [f32; 3]| *p = to(Vec3::from(*p)).to_array().map(geom::r3);
        s.quads.iter_mut().for_each(|q| q.p.iter_mut().for_each(bend));
        s.lines.iter_mut().for_each(|l| { bend(&mut l.a); bend(&mut l.b) });
        s.texts.iter_mut().for_each(|t| bend(&mut t.at));
        s.lights.iter_mut().for_each(|l| bend(&mut l.at));
        drop(to);
        let name = format!("arch:s{:x}", fxhash(&serde_json::to_string(&s).unwrap_or_default()));
        let data = json!({"kind": "site_surface", "kit": {"ground": s}});
        // (tagged as a road: streets stay when the props are put away)
        pt.put_kit("road", name, move || surface(&s), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
    }
}

fn fence(pt: &mut Painter, kind: &str, a: Vec2, b: Vec2) {
    let len = a.distance(b);
    let n = (len / 72.0).ceil().max(1.0) as usize;
    for i in 0..n {
        let (p, q) = (a.lerp(b, i as f32 / n as f32), a.lerp(b, (i + 1) as f32 / n as f32));
        let m = (p + q) * 0.5;
        // no fence through water
        if pt.e.ground(m.x, m.y) < pt.e.water_level() + 0.2 {
            continue;
        }
        let origin = Vec3::new(m.x, pt.e.ground(m.x, m.y), m.y);
        let k = (p.distance(q) / 3.0).ceil().max(1.0) as usize;
        let raw: Vec<Vec3> = (0..=k).map(|j| { let w = p.lerp(q, j as f32 / k as f32); Vec3::new(w.x, pt.e.ground(w.x, w.y), w.y) }).collect();
        let to = pt.local_frame(origin);
        let posts = raw.iter().map(|w| to(*w).to_array().map(geom::r3)).collect();
        drop(to);
        let spec = kit::FenceSpec { kind: kind.into(), posts, seed: 1 };
        let name = format!("arch:f{:x}", fxhash(&serde_json::to_string(&spec).unwrap_or_default()));
        let data = json!({"kind": "site_fence", "kit": {"f": spec}});
        pt.put_kit("fence", name, move || kit::fence(&spec), origin, [0.0; 3], Vec3::ONE, [1.0; 3], false, data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paved ground comes back from a scene as it was, by the same door the engine uses (kit::from_data).
    #[test]
    fn ground_is_rebuilt_from_its_recipe() {
        let s = SurfaceSpec {
            quads: vec![SurfaceQuad { s: "concrete".into(), p: [[-12.345, 0.02, 3.0], [35.5, 0.021, 3.0], [35.5, 0.5, 47.125], [-12.345, 0.4, 47.125]], uv: [[0.0, 0.0], [47.8, 0.0], [47.8, 44.1], [0.0, 44.1]] }],
            lines: vec![PaintLine { a: [0.0, 0.1, 0.0], b: [30.0, 0.1, 4.0], w: 0.15, c: "yellow".into() }],
            texts: vec![PaintText { at: [5.0, 0.1, 5.0], dir: [1.0, 0.0], h: 6.0, c: "white".into(), text: "27L".into() }],
            lights: vec![GroundLight { at: [1.0, 0.0, 1.0], c: "green".into(), h: 0.3 }],
        };
        let (a, b) = (surface(&s), kit::from_data(&json!({"kit": {"ground": s}})).expect("the recipe is read"));
        assert_eq!(a.indices, b.indices);
        for (p, q) in a.vertices.iter().zip(&b.vertices) {
            assert!(Vec3::from(p.pos).distance(Vec3::from(q.pos)) < 0.002);
        }
    }
}
