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
    /// Re-render the third / fourth shadow cascade every n-th frame (1 = every frame).
    pub shadow_update_mid: u32,
    pub shadow_update_far: u32,
    /// Shadow caster detail: 1 = one LOD step per shadow texel like a screen pixel, lower = more detail.
    pub shadow_lod_bias: f32,
    /// Extra factor on `shadow_lod_bias` for the farthest cascade.
    pub shadow_far_lod_bias: f32,
    /// Casters smaller than this many shadow texels are skipped.
    pub shadow_min_texels: f32,
    // level of detail and culling
    /// Random spread of each instance's LOD switch distance (fraction).
    pub lod_jitter: f32,
    /// Hi-Z occlusion culling of vegetation against last frame's depth.
    pub occlusion_culling: bool,
    /// Trees smaller than this many pixels are thinned out and the rest enlarged (0 = off).
    pub tree_thin_pixels: f32,
    pub tree_thin_min_keep: f32,
    /// Depth pre-pass for this many of the nearest vegetation LODs (0 = off): each pixel is shaded once.
    pub depth_prepass_lods: u32,
    /// Internal resolution as a fraction of the window (0.5 = half, 2.0 = supersampling).
    pub render_scale: f32,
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
            exposure: 0.6,
            saturation: 1.05,
            wind: 1.0,
            shadow_resolution: 2048,
            shadow_distance: 700.0,
            shadow_strength: 1.0,
            shadow_update_mid: 2,
            shadow_update_far: 4,
            shadow_lod_bias: 1.0,
            shadow_far_lod_bias: 2.5,
            shadow_min_texels: 2.0,
            lod_jitter: 0.12,
            occlusion_culling: true,
            tree_thin_pixels: 3.0,
            tree_thin_min_keep: 0.08,
            depth_prepass_lods: 3,
            render_scale: 1.0,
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
