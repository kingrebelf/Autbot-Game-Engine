//! Local lights: lamps, torches, street lights, fires. Point and spot lights carried by entities, and
//! the light of glowing particle effects (fire, explosions). The 64 that matter most to the view shade
//! the frame (shaders/lighting.wgsl, `local_lights`); they do not cast shadows.

use crate::renderer::{LightGpu, MAX_LIGHTS};
use glam::{DMat3, DQuat, DVec3};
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
}

impl Default for EntityLight {
    fn default() -> Self {
        EntityLight { color: "#ffd9a8".into(), brightness: 1.0, range: 12.0, spot: 0.0, direction: [0.0, -1.0, 0.0], offset: [0.0; 3], flicker: 0.0, on: true }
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
        "torch" => EntityLight { color: "#ffa050".into(), brightness: 0.6, range: 10.0, flicker: 0.6, ..d },
        "candle" => EntityLight { color: "#ff9a40".into(), brightness: 0.12, range: 4.0, flicker: 0.5, ..d },
        "street" => EntityLight { color: "#ffd8a0".into(), brightness: 5.0, range: 22.0, spot: 120.0, ..d },
        "spot" => EntityLight { color: "#ffffff".into(), brightness: 8.0, range: 30.0, spot: 40.0, ..d },
        "lantern" => EntityLight { color: "#ffb860".into(), brightness: 0.5, range: 9.0, flicker: 0.2, ..d },
        "neon" => EntityLight { color: "#ff40c0".into(), brightness: 0.8, range: 6.0, ..d },
        "campfire" => EntityLight { color: "#ff8a30".into(), brightness: 1.5, range: 14.0, flicker: 0.7, offset: [0.0, 0.5, 0.0], ..d },
        _ => return None,
    })
}

pub fn check(l: &EntityLight) -> Result<(), String> {
    crate::game_ui::color(&l.color)?;
    let nums = [l.brightness, l.range, l.spot, l.flicker];
    if nums.iter().chain(l.direction.iter()).chain(l.offset.iter()).any(|x| !x.is_finite()) {
        return Err("light numbers must be finite".into());
    }
    if !(0.0..=10_000.0).contains(&l.brightness) || !(0.1..=1000.0).contains(&l.range) || !(0.0..=179.0).contains(&l.spot) || !(0.0..=1.0).contains(&l.flicker) {
        return Err("light: brightness 0..10000, range 0.1..1000 m, spot 0..179 degrees, flicker 0..1".into());
    }
    Ok(())
}

/// A light's fields merged over a base (a preset name or the current light).
pub fn merge(base: &EntityLight, p: &Value) -> Result<EntityLight, String> {
    let mut v = serde_json::to_value(base).map_err(|e| e.to_string())?;
    if let Some(o) = p.as_object() {
        for (k, val) in o {
            if k == "preset" || k == "id" {
                continue;
            }
            if v.get(k).is_none() {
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
    LightGpu { pos_range: [rel.x as f32, rel.y as f32, rel.z as f32, l.range], color: [c[0] * b, c[1] * b, c[2] * b, outer], dir_inner: [dir.x as f32, dir.y as f32, dir.z as f32, inner] }
}

/// The lights that matter most to the view: those whose reach comes nearest the camera.
pub fn pick(mut lights: Vec<LightGpu>) -> Vec<LightGpu> {
    let key = |l: &LightGpu| (glam::Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).length() - l.pos_range[3]).max(0.0) - l.color[0].max(l.color[1]).max(l.color[2]) * 1e-3;
    lights.retain(|l| glam::Vec3::new(l.pos_range[0], l.pos_range[1], l.pos_range[2]).length() < l.pos_range[3] + 3000.0);
    lights.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    lights.truncate(MAX_LIGHTS);
    lights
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
        Tool::new("set_light", "lights", "Give an entity a light, change it, or take it away. Starts from a preset or from the entity's current light; any field can be given. Lights turn and move with the entity. Up to 64 lights shade a frame (those nearest the view); they cast no shadows.")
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
            .param(any("light", "Light fields over the preset: color, brightness, range, spot, direction, flicker."))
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
        Tool::new("list_lights", "lights", "Every entity with a light, and how many lights shade the current frame.")
            .returns("{lights: [{id, name, position, light}], drawn}")
            .run(|e, _| {
                let c = e.scripts.ctx.borrow();
                let v: Vec<Value> = c.entities.iter().filter_map(|x| x.light.as_ref().map(|l| json!({"id": x.id, "name": x.name, "position": x.position, "light": l}))).collect();
                Ok(json!({"lights": v, "drawn": e.lights_drawn}))
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // more than 64: the ones whose reach is nearest the camera are kept
        let many: Vec<LightGpu> = (0..100).map(|i| LightGpu { pos_range: [i as f32 * 10.0, 0.0, 0.0, 5.0], color: [1.0, 1.0, 1.0, -2.0], dir_inner: [0.0; 4] }).collect();
        let kept = pick(many);
        assert_eq!(kept.len(), MAX_LIGHTS);
        assert!(kept.iter().all(|l| l.pos_range[0] < 650.0));
    }
}
