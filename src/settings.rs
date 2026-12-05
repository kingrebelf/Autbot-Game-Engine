use serde::{Deserialize, Serialize};

/// Render/world settings. Every field can be changed live from the console,
/// the JSON-RPC API or MCP (`set` command / `set_settings` method).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // world
    pub seed: u32,
    pub world_size: f32,
    pub water_level: f32,
    // view distances (metres)
    pub tree_distance: f32,
    pub ground_distance: f32,
    pub grass_distance: f32,
    pub lod0: f32,
    pub lod1: f32,
    pub lod2: f32,
    pub canopy_height: f32,
    // lighting
    pub time_of_day: f32,
    pub time_scale: f32,
    pub fog_density: f32,
    pub fog_falloff: f32,
    pub exposure: f32,
    pub saturation: f32,
    pub wind: f32,
    pub shadow_resolution: u32,
    pub shadow_distance: f32,
    pub shadow_strength: f32,
    // image quality (see docs: lighting)
    /// Screen-space ambient occlusion strength, 0..1.
    pub ao: f32,
    /// Canopy sky occlusion from the top-down vegetation map, 0..1 (0 disables the map).
    pub sky_occlusion: f32,
    /// Screen-space bounce light strength.
    pub bounce: f32,
    /// Forest mist density per metre (drives sun shafts). 0 disables volumetrics.
    pub mist: f32,
    /// Bloom mix, 0..0.3.
    pub bloom: f32,
    pub contrast: f32,
    /// Sharpening after anti-aliasing, 0..1.
    pub sharpen: f32,
    pub vignette: f32,
    /// How fast auto exposure adapts (1/s).
    pub exposure_speed: f32,
    /// "agx" or "aces".
    pub tonemap: String,
    /// -1 cool .. +1 warm.
    pub white_balance: f32,
    /// Temporal anti-aliasing.
    pub taa: bool,
    // output
    pub msaa: u32,
    pub fov: f32,
    pub vsync: bool,
    pub hud: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 1337,
            world_size: 80_000.0,
            water_level: 40.0,
            tree_distance: 3000.0,
            ground_distance: 220.0,
            grass_distance: 55.0,
            lod0: 45.0,
            lod1: 170.0,
            lod2: 600.0,
            canopy_height: 1.0,
            time_of_day: 9.5,
            time_scale: 0.0,
            fog_density: 0.00005,
            fog_falloff: 0.0018,
            exposure: 1.0,
            saturation: 1.05,
            wind: 1.0,
            shadow_resolution: 2048,
            shadow_distance: 700.0,
            shadow_strength: 1.0,
            ao: 1.0,
            sky_occlusion: 1.0,
            bounce: 1.0,
            mist: 0.0018,
            bloom: 0.05,
            contrast: 1.06,
            sharpen: 0.5,
            vignette: 0.25,
            exposure_speed: 1.5,
            tonemap: "agx".into(),
            white_balance: 0.15,
            taa: true,
            msaa: 4,
            fov: 70.0,
            vsync: false,
            hud: true,
        }
    }
}

impl Settings {
    pub fn apply_preset(&mut self, name: &str) -> bool {
        match name {
            "low" => {
                self.tree_distance = 1200.0;
                self.ground_distance = 110.0;
                self.grass_distance = 25.0;
                self.lod0 = 25.0;
                self.lod1 = 90.0;
                self.lod2 = 300.0;
                self.shadow_resolution = 1024;
                self.shadow_distance = 300.0;
                self.msaa = 1;
            }
            "medium" => {
                self.tree_distance = 2000.0;
                self.ground_distance = 160.0;
                self.grass_distance = 40.0;
                self.lod0 = 35.0;
                self.lod1 = 130.0;
                self.lod2 = 450.0;
                self.shadow_resolution = 2048;
                self.shadow_distance = 500.0;
                self.msaa = 4;
            }
            "high" => {
                let d = Settings::default();
                self.tree_distance = d.tree_distance;
                self.ground_distance = d.ground_distance;
                self.grass_distance = d.grass_distance;
                self.lod0 = d.lod0;
                self.lod1 = d.lod1;
                self.lod2 = d.lod2;
                self.shadow_resolution = d.shadow_resolution;
                self.shadow_distance = d.shadow_distance;
                self.msaa = 4;
            }
            "ultra" => {
                self.tree_distance = 5000.0;
                self.ground_distance = 320.0;
                self.grass_distance = 80.0;
                self.lod0 = 70.0;
                self.lod1 = 260.0;
                self.lod2 = 1000.0;
                self.shadow_resolution = 4096;
                self.shadow_distance = 1000.0;
                self.msaa = 4;
            }
            _ => return false,
        }
        true
    }

    /// Set a field by name from a JSON value (used by console + API).
    pub fn set_field(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        let mut obj = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let map = obj.as_object_mut().unwrap();
        if !map.contains_key(key) {
            return Err(format!("unknown setting '{key}'"));
        }
        map.insert(key.to_string(), value);
        *self = serde_json::from_value(obj).map_err(|e| format!("bad value for {key}: {e}"))?;
        Ok(())
    }
}
