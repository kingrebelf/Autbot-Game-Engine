//! The inspector's model: every field of an entity as an editable value, read from the entity's JSON (as
//! `get_entity` returns it) and turned back into the parameters of `update_entity` / `set_light` holding only
//! what changed. Pure data, unit-tested; the panel in gui.rs only draws these fields.

use serde_json::{json, Map, Value};

/// The light an entity carries, as the inspector edits it.
#[derive(Clone, Debug, PartialEq)]
pub struct LightFields {
    pub color: [f32; 3],
    pub brightness: f32,
    pub range: f32,
    pub spot: f32,
    pub flicker: f32,
    pub on: bool,
}

impl Default for LightFields {
    fn default() -> Self {
        LightFields { color: [1.0, 0.85, 0.66], brightness: 1.0, range: 12.0, spot: 0.0, flicker: 0.0, on: true }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Fields {
    pub id: u32,
    pub name: String,
    pub mesh: String,
    pub position: [f64; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
    pub color: [f32; 3],
    pub emissive: f32,
    pub snap_to_ground: bool,
    pub collider: bool,
    pub dynamic: bool,
    pub upright: bool,
    pub material: String,
    /// kg; 0 = density times volume.
    pub mass: f64,
    /// kg/m^3; 0 = the material's.
    pub density: f64,
    /// Mass in effect (from `physics.mass`), read only.
    pub mass_in_effect: f64,
    /// Comma-separated.
    pub tags: String,
    /// Pretty-printed JSON.
    pub data: String,
    pub script: String,
    pub animation: String,
    pub animation_speed: f32,
    pub light: Option<LightFields>,
    pub body: String,
    /// Parent entity (0 = none), when the engine has hierarchies.
    pub parent: u32,
}

/// "#rrggbb" -> linear-ish [0..1] channels (as written; no colour management).
pub fn hex_to_rgb(s: &str) -> Option<[f32; 3]> {
    let h = s.trim().trim_start_matches('#');
    let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
    let (r, g, b) = match h.len() {
        3 => (v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17),
        6 | 8 => (v(0, 2)?, v(2, 2)?, v(4, 2)?),
        _ => return None,
    };
    Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

pub fn rgb_to_hex(c: [f32; 3]) -> String {
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

fn arr3(v: &Value, default: f64) -> [f64; 3] {
    let a = v.as_array();
    let g = |i: usize| a.and_then(|a| a.get(i)).and_then(Value::as_f64).unwrap_or(default);
    [g(0), g(1), g(2)]
}

/// "a, b ,c" -> ["a", "b", "c"] (empty parts dropped).
pub fn split_tags(s: &str) -> Vec<String> {
    s.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

impl Fields {
    pub fn from_entity(e: &Value) -> Fields {
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let f = |k: &str, d: f64| e.get(k).and_then(Value::as_f64).unwrap_or(d);
        let b = |k: &str, d: bool| e.get(k).and_then(Value::as_bool).unwrap_or(d);
        let c = arr3(&e["color"], 1.0);
        let light = e.get("light").filter(|l| l.is_object()).map(|l| LightFields {
            color: l.get("color").and_then(Value::as_str).and_then(hex_to_rgb).unwrap_or(LightFields::default().color),
            brightness: l.get("brightness").and_then(Value::as_f64).unwrap_or(1.0) as f32,
            range: l.get("range").and_then(Value::as_f64).unwrap_or(12.0) as f32,
            spot: l.get("spot").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            flicker: l.get("flicker").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            on: l.get("on").and_then(Value::as_bool).unwrap_or(true),
        });
        let data = match e.get("data") {
            None | Some(Value::Null) => String::new(),
            Some(d) => serde_json::to_string_pretty(d).unwrap_or_default(),
        };
        Fields {
            id: e.get("id").and_then(Value::as_u64).unwrap_or(0) as u32,
            name: s("name"),
            mesh: s("mesh"),
            position: arr3(&e["position"], 0.0),
            rotation: arr3(&e["rotation"], 0.0),
            scale: arr3(&e["scale"], 1.0),
            color: [c[0] as f32, c[1] as f32, c[2] as f32],
            emissive: f("emissive", 0.0) as f32,
            snap_to_ground: b("snap_to_ground", false),
            collider: b("collider", true),
            dynamic: b("dynamic", false),
            upright: b("upright", false),
            material: s("material"),
            mass: f("mass", 0.0),
            density: f("density", 0.0),
            mass_in_effect: e.get("physics").and_then(|p| p.get("mass")).and_then(Value::as_f64).unwrap_or(0.0),
            tags: e.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            data,
            script: s("script"),
            animation: s("animation"),
            animation_speed: f("animation_speed", 1.0) as f32,
            light,
            body: s("body"),
            parent: e.get("parent").and_then(Value::as_u64).unwrap_or(0) as u32,
        }
    }

    /// `update_entity` parameters for what differs from `orig` (with `id`), or None when nothing changed.
    /// The light and the parent are not here (`set_light`, `set_parent`). Bad data JSON is an error.
    pub fn update_params(&self, orig: &Fields) -> Result<Option<Map<String, Value>>, String> {
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.to_string(), v);
        };
        if self.name != orig.name {
            put("name", json!(self.name));
        }
        if self.mesh != orig.mesh && !self.mesh.trim().is_empty() {
            put("mesh", json!(self.mesh.trim()));
        }
        if self.position != orig.position {
            put("position", json!(self.position));
        }
        if self.rotation != orig.rotation {
            put("rotation", json!(self.rotation));
        }
        if self.scale != orig.scale {
            put("scale", json!(self.scale.map(|v| v.max(1e-3))));
        }
        if self.color != orig.color {
            put("color", json!(self.color.map(|v| ((v.clamp(0.0, 1.0) * 1e4).round() / 1e4) as f64)));
        }
        if self.emissive != orig.emissive {
            put("emissive", json!(self.emissive.max(0.0)));
        }
        for (k, a, b) in [("snap_to_ground", self.snap_to_ground, orig.snap_to_ground), ("collider", self.collider, orig.collider), ("dynamic", self.dynamic, orig.dynamic), ("upright", self.upright, orig.upright)] {
            if a != b {
                put(k, json!(a));
            }
        }
        if self.material != orig.material {
            put("material", json!(self.material.trim()));
        }
        if self.mass != orig.mass {
            put("mass", json!(self.mass.max(0.0)));
        }
        if self.density != orig.density {
            put("density", json!(self.density.max(0.0)));
        }
        if split_tags(&self.tags) != split_tags(&orig.tags) {
            put("tags", json!(split_tags(&self.tags)));
        }
        if self.data.trim() != orig.data.trim() {
            let v: Value = if self.data.trim().is_empty() { Value::Null } else { serde_json::from_str(&self.data).map_err(|e| format!("data is not valid JSON: {e}"))? };
            put("data", v);
        }
        if self.script != orig.script {
            put("script", json!(self.script));
        }
        if self.animation != orig.animation {
            put("animation", json!(self.animation));
        }
        if self.animation_speed != orig.animation_speed {
            put("animation_speed", json!(self.animation_speed));
        }
        if m.is_empty() {
            return Ok(None);
        }
        m.insert("id".into(), json!(self.id));
        Ok(Some(m))
    }

    /// `set_light` parameters when the light changed: a new or changed light, or `remove`.
    pub fn light_params(&self, orig: &Fields) -> Option<Value> {
        match (&self.light, &orig.light) {
            (a, b) if a == b => None,
            (None, Some(_)) => Some(json!({"id": self.id, "remove": true})),
            (Some(l), _) => Some(json!({"id": self.id, "color": rgb_to_hex(l.color), "brightness": l.brightness.max(0.0), "range": l.range.clamp(0.1, 1000.0), "spot": l.spot.clamp(0.0, 179.0), "flicker": l.flicker.clamp(0.0, 1.0), "on": l.on})),
            (None, None) => None,
        }
    }
}

/// Keep only the fields a tool accepts (a `get_entity` result has extras such as `physics` and `id`).
pub fn only_params(tool: &str, v: &Value) -> Map<String, Value> {
    let names: Vec<&str> = crate::tools::find(tool).map(|t| t.params.iter().map(|p| p.name).collect()).unwrap_or_default();
    v.as_object().map(|m| m.iter().filter(|(k, val)| names.contains(&k.as_str()) && !val.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity() -> Value {
        json!({"id": 7, "name": "lamp post", "mesh": "cylinder", "position": [1.0, 2.0, 3.0], "rotation": [0.0, 0.0, 0.0],
            "scale": [0.2, 4.0, 0.2], "color": [0.5, 0.5, 0.5], "emissive": 0.0, "snap_to_ground": true, "script": "",
            "tags": ["street", "light"], "data": {"hp": 3}, "collider": true, "material": "iron",
            "light": {"color": "#ffd9a8", "brightness": 4.0, "range": 20.0, "spot": 0.0, "direction": [0, -1, 0], "offset": [0, 2, 0], "flicker": 0.0, "on": true},
            "physics": {"mass": 1234.5}})
    }

    #[test]
    fn reads_every_field() {
        let f = Fields::from_entity(&entity());
        assert_eq!(f.id, 7);
        assert_eq!(f.name, "lamp post");
        assert_eq!(f.scale, [0.2, 4.0, 0.2]);
        assert_eq!(f.tags, "street, light");
        assert!(f.snap_to_ground && f.collider && !f.dynamic);
        assert_eq!(f.material, "iron");
        assert_eq!(f.mass_in_effect, 1234.5);
        assert!(f.data.contains("\"hp\": 3"));
        let l = f.light.as_ref().unwrap();
        assert_eq!(l.brightness, 4.0);
        assert!((l.color[0] - 1.0).abs() < 1e-6 && (l.color[1] - 0xd9 as f32 / 255.0).abs() < 1e-6);
        // defaults for missing fields
        let g = Fields::from_entity(&json!({"id": 1, "mesh": "cube"}));
        assert_eq!(g.scale, [1.0; 3]);
        assert!(g.collider);
        assert!(g.light.is_none() && g.data.is_empty());
    }

    #[test]
    fn unchanged_gives_nothing() {
        let f = Fields::from_entity(&entity());
        assert_eq!(f.update_params(&f).unwrap(), None);
        assert_eq!(f.light_params(&f), None);
    }

    #[test]
    fn only_changes_are_sent() {
        let orig = Fields::from_entity(&entity());
        let mut f = orig.clone();
        f.position[1] = 5.0;
        f.tags = "street,  light , lamp,".into();
        f.dynamic = true;
        f.data = "{\"hp\": 4}".into();
        let p = f.update_params(&orig).unwrap().unwrap();
        assert_eq!(p["id"], 7);
        assert_eq!(p["position"], json!([1.0, 5.0, 3.0]));
        assert_eq!(p["tags"], json!(["street", "light", "lamp"]));
        assert_eq!(p["dynamic"], true);
        assert_eq!(p["data"], json!({"hp": 4}));
        assert_eq!(p.len(), 5, "{p:?}");
        // whitespace-only tag edits are no change
        let mut g = orig.clone();
        g.tags = "street,light".into();
        assert_eq!(g.update_params(&orig).unwrap(), None);
    }

    #[test]
    fn the_params_pass_the_tool_validation() {
        let orig = Fields::from_entity(&entity());
        let mut f = orig.clone();
        f.name = "renamed".into();
        f.scale = [0.0, 2.0, 1.0];
        f.color = [2.0, 0.25, -1.0];
        f.mass = 50.0;
        let p = Value::Object(f.update_params(&orig).unwrap().unwrap());
        crate::tools::find("update_entity").unwrap().validate(&p).unwrap();
        assert_eq!(p["color"], json!([1.0, 0.25, 0.0]));
        assert!(p["scale"][0].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn bad_data_json_is_an_error() {
        let orig = Fields::from_entity(&entity());
        let mut f = orig.clone();
        f.data = "{oops".into();
        assert!(f.update_params(&orig).unwrap_err().contains("data is not valid JSON"));
        f.data = String::new();
        assert_eq!(f.update_params(&orig).unwrap().unwrap()["data"], Value::Null);
    }

    #[test]
    fn light_changes() {
        let orig = Fields::from_entity(&entity());
        let mut f = orig.clone();
        f.light.as_mut().unwrap().range = 30.0;
        let p = f.light_params(&orig).unwrap();
        assert_eq!(p["range"], 30.0);
        assert_eq!(p["color"], "#ffd9a8");
        crate::tools::find("set_light").unwrap().validate(&p).unwrap();
        f.light = None;
        assert_eq!(f.light_params(&orig).unwrap()["remove"], true);
    }

    #[test]
    fn colours_and_params_filter() {
        assert_eq!(rgb_to_hex([1.0, 0.5, 0.0]), "#ff8000");
        assert_eq!(hex_to_rgb("#f80"), Some([1.0, 0x88 as f32 / 255.0, 0.0]));
        assert_eq!(hex_to_rgb("nope"), None);
        let m = only_params("spawn_entity", &entity());
        assert!(m.contains_key("mesh") && m.contains_key("tags") && !m.contains_key("id") && !m.contains_key("physics") && !m.contains_key("light"));
        crate::tools::find("spawn_entity").unwrap().validate(&Value::Object(m)).unwrap();
    }
}
