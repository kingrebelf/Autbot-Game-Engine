//! Local lights: lamps, torches, street lights, fires. Point and spot lights carried by entities, and
//! the light of glowing particle effects (fire, explosions). Up to `max_lights` (4096) that matter most to the view
//! shade the frame (shaders/lighting.wgsl, `local_lights`). Lights with `shadows` cast shadows: by ray tracing on GPUs
//! that can (the brightest few at each pixel), else from shadow maps for the nearest few (`ShadowPlan` below).
//!
//! Clustered shading: each frame a compute pass (shaders/light_clusters.wgsl) sorts the lights into a grid of
//! `CLUSTER_X` x `CLUSTER_Y` screen tiles by `CLUSTER_Z` depth slices (spaced exponentially) and writes, per
//! cluster, the list of lights whose sphere of reach touches it; a pixel finds its cluster from its position and
//! loops over that list only. `bin` below is the same binning on the CPU, for the tests. Where a point falls outside
//! the view (or clustering is off) the first `FALLBACK_LIGHTS` (the nearest) are used instead.

use crate::renderer::{LightGpu, MAX_LIGHTS};
use glam::{DMat3, DQuat, DVec3, Mat4, Vec3, Vec4};

/// Screen tiles across and down, and depth slices: the cluster grid (light_clusters.wgsl and lighting.wgsl agree).
pub const CLUSTER_X: usize = 16;
pub const CLUSTER_Y: usize = 9;
pub const CLUSTER_Z: usize = 24;
pub const CLUSTERS: usize = CLUSTER_X * CLUSTER_Y * CLUSTER_Z;
/// Slice 0 runs from the eye to `SLICE_Z0` metres; slice k (1..) from Z0 * R^(k-1) to Z0 * R^k; the last to infinity.
pub const SLICE_Z0: f32 = 2.0;
/// R: 22 steps from 2 m to 3 km.
pub const SLICE_R: f32 = 1.394_337;
/// Room for light indices in all clusters together; a frame that needs more drops the overflow.
pub const MAX_LIGHT_INDICES: usize = 1 << 18;
/// Lights a pixel loops over when it has no cluster (outside the view, or clustering off).
pub const FALLBACK_LIGHTS: usize = 64;
/// Most lights one screen tile keeps before the depth slices (the nearest win).
pub const TILE_LIGHTS: usize = 2048;
/// Bytes before the lights in the lights buffer: counts (vec4u) and the view-projection the clusters were cut with.
pub const LIGHTS_HEADER: usize = 16 + 64;
/// Size of the whole lights buffer: header, lights, cluster grid (offset, count), indices.
pub const LIGHTS_BUFFER: usize = LIGHTS_HEADER + MAX_LIGHTS * std::mem::size_of::<LightGpu>() + CLUSTERS * 8 + MAX_LIGHT_INDICES * 4;

/// Depth slice of a view depth (metres along the view axis).
pub fn slice_of(depth: f32) -> usize {
    if depth < SLICE_Z0 {
        return 0;
    }
    (1.0 + ((depth / SLICE_Z0).ln() / SLICE_R.ln()).floor()).clamp(1.0, (CLUSTER_Z - 1) as f32) as usize
}

/// Near and far view depth of a slice.
pub fn slice_bounds(k: usize) -> (f32, f32) {
    let z = |i: usize| if i == 0 { 0.0 } else if i >= CLUSTER_Z { f32::INFINITY } else { SLICE_Z0 * SLICE_R.powi(i as i32 - 1) };
    (z(k), z(k + 1))
}

/// The cluster of a camera-relative point, or None outside the view.
pub fn cluster_of(vp: Mat4, rel: Vec3) -> Option<usize> {
    let c = vp * rel.extend(1.0);
    if c.w <= 0.0 {
        return None;
    }
    let ndc = c.truncate().truncate() / c.w;
    if ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0 {
        return None;
    }
    let tx = (((ndc.x * 0.5 + 0.5) * CLUSTER_X as f32) as usize).min(CLUSTER_X - 1);
    let ty = (((0.5 - ndc.y * 0.5) * CLUSTER_Y as f32) as usize).min(CLUSTER_Y - 1);
    Some((ty * CLUSTER_X + tx) * CLUSTER_Z + slice_of(c.w))
}

/// The four side planes of a screen tile (inside: dot >= 0), normalised, and the depth plane (the view axis).
pub fn tile_planes(vp: Mat4, tx: usize, ty: usize) -> ([Vec4; 4], Vec4) {
    let (r0, r1, r3) = (vp.row(0), vp.row(1), vp.row(3));
    let x0 = -1.0 + 2.0 * tx as f32 / CLUSTER_X as f32;
    let x1 = -1.0 + 2.0 * (tx + 1) as f32 / CLUSTER_X as f32;
    let y1 = 1.0 - 2.0 * ty as f32 / CLUSTER_Y as f32;
    let y0 = 1.0 - 2.0 * (ty + 1) as f32 / CLUSTER_Y as f32;
    let n = |p: Vec4| p / p.truncate().length().max(1e-20);
    ([n(r0 - r3 * x0), n(r3 * x1 - r0), n(r1 - r3 * y0), n(r3 * y1 - r1)], n(r3))
}

/// A light's sphere against a tile (side planes, and not wholly behind the eye). Padded a little so a point on a
/// tile's edge never misses a light that reaches it.
pub fn in_tile(l: &LightGpu, planes: &[Vec4; 4], depth: Vec4) -> bool {
    let c = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).extend(1.0);
    let r = l.pos_range[3] * 1.001 + 0.01;
    planes.iter().all(|p| p.dot(c) >= -r) && depth.dot(c) >= -r
}

/// A light's sphere against a depth slice.
pub fn in_slice(l: &LightGpu, depth: Vec4, k: usize) -> bool {
    let c = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).extend(1.0);
    let r = l.pos_range[3] * 1.001 + 0.01;
    let (lo, hi) = slice_bounds(k);
    let d = depth.dot(c);
    d + r >= lo * 0.999 && d - r <= hi * 1.001
}

/// The clusters on the CPU, as light_clusters.wgsl makes them: per cluster (offset, count) into the index list,
/// lights in each cluster in the order given (nearest first).
pub fn bin(vp: Mat4, lights: &[LightGpu]) -> (Vec<[u32; 2]>, Vec<u32>) {
    let mut grid = vec![[0u32; 2]; CLUSTERS];
    let mut idx = vec![];
    for ty in 0..CLUSTER_Y {
        for tx in 0..CLUSTER_X {
            let (planes, depth) = tile_planes(vp, tx, ty);
            let tile: Vec<usize> = (0..lights.len()).filter(|&i| in_tile(&lights[i], &planes, depth)).take(TILE_LIGHTS).collect();
            for k in 0..CLUSTER_Z {
                let start = idx.len();
                idx.extend(tile.iter().filter(|&&i| in_slice(&lights[i], depth, k)).map(|&i| i as u32));
                let count = (idx.len() - start).min(MAX_LIGHT_INDICES.saturating_sub(start));
                idx.truncate(start + count);
                grid[(ty * CLUSTER_X + tx) * CLUSTER_Z + k] = [start as u32, count as u32];
            }
        }
    }
    (grid, idx)
}
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Brightness 1 lights a surface at 1 m as the noon sun does.
const SUN: f32 = 3.0;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct EntityLight {
    /// #rrggbb
    pub color: String,
    /// 1 = as bright as the noon sun at 1 m (a lamp is about 1, a street light 4, a torch 0.6)
    pub brightness: f32,
    /// metres; nothing is lit beyond
    pub range: f32,
    /// full cone angle in degrees for a spot light (0 = shines every way)
    pub spot: f32,
    /// spot direction in the entity's own frame (it turns with the entity)
    pub direction: [f32; 3],
    /// where the light is in the entity's own frame, metres (before scale)
    pub offset: [f32; 3],
    /// 0 steady .. 1 a guttering flame
    pub flicker: f32,
    pub on: bool,
    /// lit only once it is dark (street lamps)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dusk: bool,
    /// casts shadows (the `local_shadows` setting): ray traced where the GPU can, else from shadow maps
    pub shadows: bool,
    /// radius of the glowing part, metres: the larger, the softer its shadows' edges
    pub size: f32,
    /// it stands for all the light of a room (roomlight.rs): near by, the room is lit by this instead
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<Box<crate::roomlight::RoomLight>>,
}

impl EntityLight {
    /// Whether it shines when the night is `dark` (0 by day .. 1).
    pub fn shines(&self, dark: f32) -> bool {
        self.on && self.brightness > 0.0 && (!self.dusk || dark > 0.05)
    }
}

impl Default for EntityLight {
    fn default() -> Self {
        EntityLight { color: "#ffd9a8".into(), brightness: 1.0, range: 12.0, spot: 0.0, direction: [0.0, -1.0, 0.0], offset: [0.0; 3], flicker: 0.0, on: true, dusk: false, shadows: true, size: 0.1, room: None }
    }
}

pub const PRESETS: &[(&str, &str)] = &[
    ("lamp", "a warm household lamp"),
    ("torch", "a flickering hand torch or wall sconce"),
    ("candle", "a small flickering candle"),
    ("street", "a tall street light shining down"),
    ("spot", "a white spot light shining down (stage, searchlight)"),
    ("lantern", "a hanging oil lantern"),
    ("neon", "a coloured sign glow"),
    ("campfire", "the glow of a camp fire"),
];

pub fn preset(name: &str) -> Option<EntityLight> {
    let d = EntityLight::default();
    Some(match name {
        "lamp" => d,
        "torch" => EntityLight { color: "#ffa050".into(), brightness: 0.6, range: 10.0, flicker: 0.6, size: 0.08, ..d },
        "candle" => EntityLight { color: "#ff9a40".into(), brightness: 0.12, range: 4.0, flicker: 0.5, shadows: false, size: 0.02, ..d },
        "street" => EntityLight { color: "#ffd8a0".into(), brightness: 5.0, range: 22.0, spot: 120.0, size: 0.15, ..d },
        "spot" => EntityLight { color: "#ffffff".into(), brightness: 8.0, range: 30.0, spot: 40.0, ..d },
        "lantern" => EntityLight { color: "#ffb860".into(), brightness: 0.5, range: 9.0, flicker: 0.2, size: 0.08, ..d },
        "neon" => EntityLight { color: "#ff40c0".into(), brightness: 0.8, range: 6.0, shadows: false, size: 0.3, ..d },
        "campfire" => EntityLight { color: "#ff8a30".into(), brightness: 1.5, range: 14.0, flicker: 0.7, offset: [0.0, 0.5, 0.0], size: 0.4, ..d },
        _ => return None,
    })
}

pub fn check(l: &EntityLight) -> Result<(), String> {
    crate::game_ui::color(&l.color)?;
    let nums = [l.brightness, l.range, l.spot, l.flicker, l.size];
    if nums.iter().chain(l.direction.iter()).chain(l.offset.iter()).any(|x| !x.is_finite()) {
        return Err("light numbers must be finite".into());
    }
    if !(0.0..=10_000.0).contains(&l.brightness) || !(0.1..=1000.0).contains(&l.range) || !(0.0..=179.0).contains(&l.spot) || !(0.0..=1.0).contains(&l.flicker) || !(0.0..=2.0).contains(&l.size) {
        return Err("light: brightness 0..10000, range 0.1..1000 m, spot 0..179 degrees, flicker 0..1, size 0..2 m".into());
    }
    l.room.as_ref().map_or(Ok(()), |r| r.check())
}

/// A light's fields merged over a base (a preset name or the current light).
pub fn merge(base: &EntityLight, p: &Value) -> Result<EntityLight, String> {
    let mut v = serde_json::to_value(base).map_err(|e| e.to_string())?;
    if let Some(o) = p.as_object() {
        for (k, val) in o {
            if k == "preset" || k == "id" {
                continue;
            }
            if v.get(k).is_none() && k != "dusk" && k != "room" {
                let keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                let hint = crate::settings::suggest(k, keys.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                return Err(format!("unknown light field '{k}'{hint}"));
            }
            v[k] = val.clone();
        }
    }
    let l: EntityLight = serde_json::from_value(v).map_err(|e| format!("light: {e}"))?;
    check(&l)?;
    Ok(l)
}

fn base_of(p: &Value, current: Option<&EntityLight>) -> Result<EntityLight, String> {
    match p.get("preset").and_then(|v| v.as_str()) {
        Some(n) => preset(n).ok_or_else(|| {
            let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
            let hint = crate::settings::suggest(n, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            format!("no light preset '{n}'{hint}; presets: {}", names.join(", "))
        }),
        None => Ok(current.cloned().unwrap_or_default()),
    }
}

/// linear rgb of a #rrggbb colour
pub fn linear(c: &str) -> [f32; 3] {
    let v = crate::game_ui::color(c).unwrap_or(0xffff_ffff);
    let f = |s: u32| (((v >> s) & 0xff) as f32 / 255.0).powf(2.2);
    [f(0), f(8), f(16)]
}

pub fn flicker_now(t: f64, seed: u32, amount: f32) -> f32 {
    flicker(t, seed, amount)
}

fn flicker(t: f64, seed: u32, amount: f32) -> f32 {
    if amount <= 0.0 {
        return 1.0;
    }
    let s = seed as f64 * 1.731;
    let n = (t * 9.1 + s).sin() * 0.5 + (t * 23.7 + s * 2.3).sin() * 0.3 + (t * 3.3 + s * 0.7).sin() * 0.2;
    (1.0 - amount * 0.35 * (1.0 + n as f32)).max(0.0)
}

/// A light ready for the GPU. `rel`: camera-relative position; `axes`: the entity's frame in render space.
pub fn gpu(l: &EntityLight, rel: DVec3, axes: DMat3, t: f64, seed: u32) -> LightGpu {
    let c = linear(&l.color);
    let b = l.brightness * SUN * flicker(t, seed, l.flicker);
    let (outer, inner, dir) = if l.spot > 0.0 {
        let half = (l.spot * 0.5).to_radians();
        let d = (axes * glam::Vec3::from(l.direction).as_dvec3()).normalize_or(DVec3::NEG_Y);
        (half.cos(), (half * 0.75).cos(), d)
    } else {
        (-2.0, 1.0, DVec3::NEG_Y)
    };
    LightGpu {
        pos_range: [rel.x as f32, rel.y as f32, rel.z as f32, l.range],
        color: [c[0] * b, c[1] * b, c[2] * b, outer],
        dir_inner: [dir.x as f32, dir.y as f32, dir.z as f32, inner],
        shadow: [-1.0, l.size, if l.shadows { 1.0 } else { 0.0 }, 0.0],
    }
}

/// The lights that matter most to the view, at most `max` (and `MAX_LIGHTS`): those whose reach comes nearest the
/// camera, nearest first.
pub fn pick(mut lights: Vec<LightGpu>, max: usize) -> Vec<LightGpu> {
    let key = |l: &LightGpu| (glam::Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).length() - l.pos_range[3]).max(0.0) - l.color[0].max(l.color[1]).max(l.color[2]) * 1e-3;
    lights.retain(|l| glam::Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).length() < l.pos_range[3] + 3000.0);
    lights.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    lights.truncate(max.min(MAX_LIGHTS));
    lights
}

/// The nearest car in each headlamp's beam, which keeps the light off what lies behind it (lighting.wgsl `past_car`).
/// Headlamps throw no other shadows (there are hundreds in a street), and their light went right through the car ahead
/// and lit the wet road before its bumper: it seemed to float. `cars`: the frame of each car's ground (render space, unit
/// axes: right, up, back, and its middle) with its half width and half length. In the light: `shadow[3]` how far off the
/// car begins (0: none), `shadow[1]` the sides of the beam it covers, -1 less the two slopes as whole thousandths.
pub fn cars_in_beams(lights: &mut [LightGpu], cars: &[(Mat4, f32, f32)]) {
    for l in lights.iter_mut().filter(|l| l.color[3] > -1.5 && l.dir_inner[3] > 1.5) {
        let p = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]);
        if p.length() > 150.0 {
            continue;
        }
        let ahead = Vec3::new(l.dir_inner[0], l.dir_inner[1], l.dir_inner[2]);
        let side = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let mut best: Option<(f32, f32, f32)> = None;
        for &(m, hx, hz) in cars {
            let (right, back, d) = (m.x_axis.truncate(), m.z_axis.truncate(), m.w_axis.truncate() - p);
            // (within reach, and not the lamp's own car)
            if d.length() > l.pos_range[3].min(45.0) || d.dot(ahead) < 0.0 || (d.dot(right).abs() < hx + 0.3 && d.dot(back).abs() < hz + 0.3) {
                continue;
            }
            let at = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| d + right * (hx * x) + back * (hz * z)).map(|c| (c.dot(ahead), c.dot(side)));
            let near = at.iter().map(|c| c.0).fold(f32::MAX, f32::min);
            // (beside the lamp: no car in front)
            if near < 0.5 || best.is_some_and(|b| b.0 < near) {
                continue;
            }
            let (lo, hi) = at.iter().fold((f32::MAX, f32::MIN), |(a, b), c| (a.min(c.1 / c.0), b.max(c.1 / c.0)));
            if lo < 0.4 && hi > -0.4 {
                best = Some((near, lo, hi));
            }
        }
        if let Some((near, lo, hi)) = best {
            let whole = |x: f32| ((x.clamp(-2.0, 2.0) + 2.0) * 1000.0).round();
            l.shadow[3] = near;
            l.shadow[1] = -1.0 - whole(lo) * 4096.0 - whole(hi);
        }
    }
}

/// The entity's frame (render space) times its rotation, for spot directions and offsets.
pub fn entity_axes(frame: DMat3, rot: DQuat) -> DMat3 {
    frame * DMat3::from_quat(rot)
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, boolean, int, num, string, Tool};
    vec![
        Tool::new("light_presets", "lights", "The built-in local lights (lamp, torch, candle, street, spot, lantern, neon, campfire) and every field.")
            .returns("{presets: [{name, about, light}]}")
            .run(|_, _| Ok(json!({"presets": PRESETS.iter().map(|(n, a)| json!({"name": n, "about": a, "light": preset(n)})).collect::<Vec<_>>()}))),
        Tool::new("set_light", "lights", "Give an entity a light, change it, or take it away. Starts from a preset or from the entity's current light; any field can be given. Lights turn and move with the entity. Up to max_lights (4096) shade a frame, those nearest the view, sorted into clusters so each pixel shades only the lights that reach it. Lights with shadows cast them (setting local_shadows): ray traced where the GPU can, else shadow maps for the nearest few.")
            .param(int("id", "The entity.").req())
            .param(string("preset", "lamp, torch, candle, street, spot, lantern, neon or campfire."))
            .param(string("color", "#rrggbb."))
            .param(num("brightness", "1 lights a surface 1 m away as the noon sun does. A lamp is about 1, a torch 0.6, a street light 5.").range(0.0, 10_000.0))
            .param(num("range", "Metres; nothing beyond is lit.").range(0.1, 1000.0))
            .param(num("spot", "Full cone angle in degrees for a spot light; 0 shines every way.").range(0.0, 179.0))
            .param(any("direction", "[x, y, z] spot direction in the entity's own frame (default straight down)."))
            .param(any("offset", "[x, y, z] where the light sits in the entity's own frame, metres."))
            .param(num("flicker", "0 steady to 1 a guttering flame.").range(0.0, 1.0))
            .param(boolean("on", "Switch it on or off."))
            .param(boolean("shadows", "Cast shadows (presets: on, but candle and neon off)."))
            .param(num("size", "Radius of the glowing part in metres: the larger, the softer its shadows.").range(0.0, 2.0))
            .param(boolean("remove", "Take the light away."))
            .returns("{id, light}")
            .run(|e, p| {
                let id = p["id"].as_u64().unwrap_or(0) as u32;
                let mut c = e.scripts.ctx.borrow_mut();
                let x = c.entities.iter_mut().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
                if p["remove"].as_bool() == Some(true) {
                    x.light = None;
                    return Ok(json!({"id": id, "light": null}));
                }
                let mut q = p.clone();
                if let Some(o) = q.as_object_mut() {
                    o.remove("remove");
                }
                let l = merge(&base_of(p, x.light.as_ref())?, &q)?;
                x.light = Some(l.clone());
                Ok(json!({"id": id, "light": l}))
            }),
        Tool::new("spawn_light", "lights", "A free-standing light: a small glowing bulb entity with a light (a preset and any fields), on the ground at [x, z] or at [x, y, z].")
            .param(any("position", "[x, y, z] in the site frame, or [x, z] for 2.5 m above the ground.").req())
            .param(string("preset", "lamp (default), torch, candle, street, spot, lantern, neon or campfire."))
            .param(any("light", "Light fields over the preset: color, brightness, range, spot, direction, flicker, shadows, size, dusk (lit only after dark)."))
            .param(string("name", "Entity name."))
            .returns("{id}")
            .run(|e, p| {
                let base = base_of(p, None)?;
                let l = merge(&base, p.get("light").unwrap_or(&Value::Null))?;
                let a = p["position"].as_array().ok_or("position must be [x, y, z] or [x, z]")?;
                let f = |i: usize| a.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let pos = match a.len() {
                    2 => [f(0), e.ground(f(0) as f32, f(1) as f32) as f64 + 2.5, f(1)],
                    3 => [f(0), f(1), f(2)],
                    _ => return Err("position must be [x, y, z] or [x, z]".into()),
                };
                let c = linear(&l.color);
                let name = p["name"].as_str().unwrap_or("light");
                let r = crate::tools::call(e, "spawn_entity", &json!({"mesh": "sphere", "name": name, "position": pos, "scale": [0.12, 0.12, 0.12], "color": c, "emissive": 4.0, "collider": false, "tags": ["light"]})).map_err(|er| er.message)?;
                let id = r["id"].as_u64().ok_or("spawn failed")? as u32;
                if let Some(x) = e.scripts.ctx.borrow_mut().entities.iter_mut().find(|x| x.id == id) {
                    x.light = Some(l);
                }
                Ok(json!({"id": id}))
            }),
        Tool::new("list_lights", "lights", "Every entity with a light, how many lights shade the current frame (fires and explosions included), the most that may (max_lights) and whether they are clustered.")
            .returns("{lights: [{id, name, position, light}], drawn, max, clustered}")
            .run(|e, _| {
                let c = e.scripts.ctx.borrow();
                let v: Vec<Value> = c.entities.iter().filter_map(|x| x.light.as_ref().map(|l| json!({"id": x.id, "name": x.name, "position": x.position, "light": l}))).collect();
                Ok(json!({"lights": v, "drawn": e.lights_drawn, "max": (e.settings.max_lights as usize).min(MAX_LIGHTS), "clustered": e.settings.clustered_lights}))
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_ahead_keeps_the_headlamps_off_the_road_before_it() {
        // a lamp 0.65 m up that shines north, and the car it is on
        let lamp = |x: f32| LightGpu { pos_range: [x, 0.65, -2.3, 40.0], color: [1.0, 1.0, 1.0, 0.8], dir_inner: [0.0, -0.06, -0.998, 2.0], shadow: [-1.0, 0.1, 0.0, 0.0] };
        let car = |x: f32, z: f32| (Mat4::from_translation(Vec3::new(x, 0.0, z)), 0.9f32, 2.3f32);
        let mut l = [lamp(0.6), LightGpu { color: [1.0, 1.0, 1.0, -2.0], ..lamp(0.6) }];
        cars_in_beams(&mut l, &[car(0.0, 0.0)]);
        assert_eq!(l[0].shadow, [-1.0, 0.1, 0.0, 0.0], "its own car");
        // one behind, one on the other side of the road, one 12 m ahead and one beyond that
        cars_in_beams(&mut l, &[car(0.0, 0.0), car(0.0, 9.0), car(-9.0, -12.0), car(0.0, -30.0), car(0.0, -14.6)]);
        assert_eq!(l[1].shadow, [-1.0, 0.1, 0.0, 0.0], "a bulb");
        assert!((l[0].shadow[3] - 10.0).abs() < 0.2, "{:?}", l[0].shadow);
        // as lighting.wgsl reads them
        let q = -1.0 - l[0].shadow[1];
        let (lo, hi) = ((q / 4096.0).floor() / 1000.0 - 2.0, (q % 4096.0) / 1000.0 - 2.0);
        assert!((lo + 0.15).abs() < 0.01 && (hi - 0.03).abs() < 0.01, "{lo} {hi}");
    }

    #[test]
    fn presets_check_and_merge() {
        for (n, _) in PRESETS {
            check(&preset(n).unwrap()).unwrap();
        }
        let l = merge(&preset("torch").unwrap(), &json!({"brightness": 2.0})).unwrap();
        assert_eq!((l.brightness, l.flicker), (2.0, 0.6));
        let err = merge(&EntityLight::default(), &json!({"brightnes": 2.0})).unwrap_err();
        assert!(err.contains("did you mean 'brightness'"), "{err}");
        assert!(merge(&EntityLight::default(), &json!({"range": -1.0})).is_err());
        assert!(base_of(&json!({"preset": "lamb"}), None).unwrap_err().contains("did you mean 'lamp'"));
    }

    #[test]
    fn spots_point_and_the_nearest_lights_win() {
        let l = preset("street").unwrap();
        let g = gpu(&l, DVec3::new(0.0, 5.0, 0.0), DMat3::IDENTITY, 0.0, 1);
        assert!(g.color[3] > 0.0 && g.dir_inner[1] < -0.99, "a spot pointing down");
        assert!((g.color[0] / linear(&l.color)[0] - 5.0 * SUN).abs() < 1e-3);
        let p = gpu(&preset("lamp").unwrap(), DVec3::ZERO, DMat3::IDENTITY, 0.0, 1);
        assert_eq!(p.color[3], -2.0);
        // flicker stays within bounds and changes over time
        let a = flicker(0.0, 3, 1.0);
        let b = flicker(0.37, 3, 1.0);
        assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b) && a != b);
        // more than the limit: the ones whose reach is nearest the camera are kept
        let many: Vec<LightGpu> = (0..100).map(|i| LightGpu { pos_range: [i as f32 * 10.0, 0.0, 0.0, 5.0], color: [1.0, 1.0, 1.0, -2.0], dir_inner: [0.0; 4], shadow: [-1.0, 0.1, 0.0, 0.0] }).collect();
        let kept = pick(many.clone(), 64);
        assert_eq!(kept.len(), 64);
        assert!(kept.iter().all(|l| l.pos_range[0] < 650.0));
        assert_eq!(pick(many, 100_000).len(), 100);
    }

    fn view(yaw: f32) -> Mat4 {
        let fwd = Vec3::new(yaw.sin(), -0.15, -yaw.cos()).normalize();
        glam::camera::rh::proj::directx::perspective_infinite_reverse(70f32.to_radians(), 16.0 / 9.0, 0.1) * glam::camera::rh::view::look_to_mat4(Vec3::ZERO, fwd, Vec3::Y)
    }

    /// A night town: `n` lights of mixed sizes scattered over a few hundred metres around the camera, nearest first.
    fn town(n: usize, seed: u32) -> Vec<LightGpu> {
        let mut h = seed.wrapping_mul(2654435761) | 1;
        let mut r = move || {
            h ^= h << 13;
            h ^= h >> 17;
            h ^= h << 5;
            h as f32 / u32::MAX as f32
        };
        let ls: Vec<LightGpu> = (0..n)
            .map(|_| {
                let p = Vec3::new(r() * 600.0 - 300.0, r() * 30.0 - 6.0, r() * 600.0 - 300.0);
                LightGpu { pos_range: [p.x, p.y, p.z, 2.0 + r() * 25.0], color: [1.0, 0.8, 0.6, -2.0], dir_inner: [0.0; 4], shadow: [-1.0, 0.1, 0.0, 0.0] }
            })
            .collect();
        pick(ls, MAX_LIGHTS)
    }

    #[test]
    fn slices_and_clusters() {
        assert_eq!(slice_of(0.5), 0);
        assert_eq!(slice_of(2.5), 1);
        assert_eq!(slice_of(1e7), CLUSTER_Z - 1);
        assert!((slice_bounds(CLUSTER_Z - 1).0 - 3000.0).abs() < 2.0, "the last slice starts at 3 km");
        for d in [0.3f32, 1.99, 2.0, 7.0, 55.0, 400.0, 2999.0, 9000.0] {
            let (lo, hi) = slice_bounds(slice_of(d));
            assert!(lo <= d * 1.0001 && d <= hi * 1.0001, "{d} in slice {} [{lo}, {hi}]", slice_of(d));
        }
        let vp = view(0.3);
        // straight ahead lands mid-screen; behind the eye has no cluster
        let fwd = Vec3::new(0.3f32.sin(), -0.15, -0.3f32.cos()).normalize();
        let c = cluster_of(vp, fwd * 50.0).unwrap();
        assert_eq!(c % CLUSTER_Z, slice_of(50.0));
        assert_eq!((c / CLUSTER_Z) % CLUSTER_X, CLUSTER_X / 2);
        assert!(cluster_of(vp, -fwd * 50.0).is_none());
    }

    /// The clusters never miss a light: at points all over the view, every light that reaches the point is in the
    /// list of the point's cluster. And the lists are short: a pixel loops over a small share of all the lights.
    #[test]
    fn binning_misses_no_light() {
        for (seed, yaw) in [(1u32, 0.0f32), (7, 2.1), (13, -1.2)] {
            let vp = view(yaw);
            let lights = town(3000, seed);
            let (grid, idx) = bin(vp, &lights);
            let inv = vp.inverse();
            let mut checked = 0;
            let mut looped = 0usize;
            for i in 0..4000 {
                // a point on a pixel ray, at a depth between 0.5 m and 400 m
                let (sx, sy) = ((i % 80) as f32 / 79.5 * 2.0 - 1.0, ((i / 80) % 50) as f32 / 49.5 * 2.0 - 1.0);
                let far = inv * Vec4::new(sx, sy, 0.5, 1.0);
                let dir = (far.truncate() / far.w).normalize();
                let fwd = (inv * Vec4::new(0.0, 0.0, 0.5, 1.0)).truncate().normalize();
                let depth = 0.5 * (400.0f32 / 0.5).powf(((i * 7919) % 1000) as f32 / 1000.0);
                let p = dir * depth / dir.dot(fwd).max(1e-3);
                let Some(c) = cluster_of(vp, p) else { continue };
                let [o, n] = grid[c];
                let list = &idx[o as usize..(o + n) as usize];
                looped += list.len();
                for (k, l) in lights.iter().enumerate() {
                    let d = Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).distance(p);
                    if d < l.pos_range[3] {
                        assert!(list.contains(&(k as u32)), "light {k} reaches {p} but is not in cluster {c}");
                        checked += 1;
                    }
                }
            }
            assert!(checked > 200, "only {checked} light-point pairs checked");
            let avg = looped as f32 / 4000.0;
            eprintln!("clusters: {} lights, a point loops over {avg:.1} on average", lights.len());
            assert!(avg < 150.0, "a pixel loops over {avg} lights on average");
            // in each cluster, lights stay nearest first
            for [o, n] in &grid {
                let l = &idx[*o as usize..(*o + *n) as usize];
                assert!(l.windows(2).all(|w| w[0] < w[1]));
            }
        }
    }

    /// The shader's buffer layout matches the CPU's, and both shaders validate.
    #[test]
    fn cluster_shaders_validate() {
        use wgpu::naga;
        let parse = |src: &str| {
            let m = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
            m
        };
        let offsets = |m: &naga::Module, name: &str| -> Vec<(String, u32)> {
            m.types.iter().find(|(_, t)| t.name.as_deref() == Some(name)).and_then(|(_, t)| match &t.inner {
                naga::TypeInner::Struct { members, .. } => Some(members.iter().map(|x| (x.name.clone().unwrap_or_default(), x.offset)).collect()),
                _ => None,
            }).unwrap_or_else(|| panic!("no struct {name}"))
        };
        let cs = parse(include_str!("../shaders/light_clusters.wgsl"));
        let full = format!("{}\n{}\n{}\n{}", include_str!("../shaders/common.wgsl"), include_str!("../shaders/planet.wgsl"), include_str!("../shaders/lighting.wgsl"), include_str!("../shaders/particle.wgsl"));
        let fs = parse(&crate::pbr::with_enable(full));
        let (a, b) = (offsets(&cs, "LightsRW"), offsets(&fs, "LocalLights"));
        let ls = std::mem::size_of::<LightGpu>();
        let want = [16u32, LIGHTS_HEADER as u32, (LIGHTS_HEADER + MAX_LIGHTS * ls) as u32, (LIGHTS_HEADER + MAX_LIGHTS * ls + CLUSTERS * 8) as u32];
        assert_eq!(a.iter().skip(1).map(|x| x.1).collect::<Vec<_>>(), want);
        assert_eq!(b.iter().skip(1).map(|x| x.1).collect::<Vec<_>>(), want);
        assert_eq!(LIGHTS_BUFFER, want[3] as usize + MAX_LIGHT_INDICES * 4);
    }

    /// The compute pass bins as `bin` does: on the GPU, each cluster holds the same lights.
    #[test]
    fn gpu_binning_matches_cpu() {
        use wgpu::util::DeviceExt;
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })) else {
            eprintln!("gpu_binning_matches_cpu: no GPU adapter here, skipped");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits { max_storage_buffer_binding_size: LIGHTS_BUFFER as u64, max_buffer_size: LIGHTS_BUFFER as u64, ..wgpu::Limits::default() },
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .expect("device");
        let vp = view(0.7);
        let lights = town(2500, 5);
        let mut data = vec![0u8; LIGHTS_BUFFER];
        data[..16].copy_from_slice(bytemuck::cast_slice(&[lights.len() as u32, 1, 0, 0]));
        data[16..LIGHTS_HEADER].copy_from_slice(bytemuck::cast_slice(&vp.to_cols_array()));
        data[LIGHTS_HEADER..LIGHTS_HEADER + lights.len() * std::mem::size_of::<LightGpu>()].copy_from_slice(bytemuck::cast_slice(&lights));
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &data, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: LIGHTS_BUFFER as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let m = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/light_clusters.wgsl").into()) });
        let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &m, entry_point: Some("bin"), compilation_options: Default::default(), cache: None });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }] });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut c = enc.begin_compute_pass(&Default::default());
            c.set_pipeline(&p);
            c.set_bind_group(0, &bg, &[]);
            c.dispatch_workgroups((CLUSTER_X * CLUSTER_Y) as u32, 1, 1);
        }
        enc.copy_buffer_to_buffer(&buf, 0, &read, 0, None);
        queue.submit([enc.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let out: Vec<u32> = bytemuck::cast_slice(&read.slice(..).get_mapped_range().unwrap()).to_vec();
        let g0 = (LIGHTS_HEADER + MAX_LIGHTS * std::mem::size_of::<LightGpu>()) / 4;
        let i0 = g0 + CLUSTERS * 2;
        let (grid, idx) = bin(vp, &lights);
        let (mut same, mut differ) = (0usize, 0usize);
        for c in 0..CLUSTERS {
            let (o, n) = (out[g0 + 2 * c] as usize, out[g0 + 2 * c + 1] as usize);
            let gpu = &out[i0 + o..i0 + o + n];
            let cpu = &idx[grid[c][0] as usize..(grid[c][0] + grid[c][1]) as usize];
            same += gpu.iter().filter(|x| cpu.contains(x)).count();
            differ += gpu.iter().filter(|x| !cpu.contains(x)).count() + cpu.iter().filter(|x| !gpu.contains(x)).count();
            assert!(gpu.windows(2).all(|w| w[0] < w[1]), "cluster {c}: lights out of order");
        }
        assert!(same > 10_000, "only {same} light-cluster pairs");
        eprintln!("gpu clusters: {same} light-cluster pairs agree, {differ} differ");
        // (float rounding may put a light that grazes a cluster's edge on one side or the other)
        assert!(differ * 1000 <= same, "GPU and CPU clusters differ in {differ} of {same}");
    }
}
