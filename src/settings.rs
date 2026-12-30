use serde::{Deserialize, Serialize};

/// Render/world settings. Every field can be changed live from the console,
/// the JSON-RPC API or MCP (`set` command / `set_settings` method).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // world
    pub seed: u32,
    /// datum radius of the home planet in metres (used when the scene has no `universe` of its own)
    pub planet_radius: f32,
    /// legacy: size of the old flat world; only used to import old scenes
    pub world_size: f32,
    pub water_level: f32,
    // view distances (metres)
    pub tree_distance: f32,
    pub ground_distance: f32,
    // world streaming (world/mod.rs)
    /// Unload the entities of far cells into the world store and bring them back as the camera nears.
    pub world_streaming: bool,
    /// Width of a world cell in metres (the grid per body follows from its radius).
    pub cell_size: f32,
    /// Cells within this many metres of the camera are live (clamped to between ground_distance and tree_distance).
    pub stream_radius: f32,
    /// Seconds of travel the streamer loads ahead along the camera's velocity.
    pub stream_lookahead_s: f32,
    /// RAM for unloaded cells; past it the least recently used go to disk.
    pub world_memory_mb: f32,
    /// Most live entities; past it the live radius shrinks.
    pub live_entity_budget: u32,
    /// Most entities brought live per frame (whole cells; at least one cell a frame).
    pub stream_apply_per_frame: u32,
    /// Interiors (entities with `interior` set) are live only within this many metres of their building.
    pub interior_radius: f32,
    pub grass_distance: f32,
    pub lod0: f32,
    pub lod1: f32,
    pub lod2: f32,
    pub canopy_height: f32,
    /// The world's time period: calendar year (negative = BCE) and technology level 0..10, -1 = usual for the year
    /// (`architect::epoch`).
    pub world_year: f32,
    pub technology: f32,
    // lighting
    pub time_of_day: f32,
    pub time_scale: f32,
    /// Real minutes that one day on the home planet takes; 0 = as long as the planet really turns.
    pub day_length_minutes: f32,
    // physics
    /// Multiplier on all gravity (1 = what the masses give).
    pub gravity_scale: f32,
    /// Extra multiplier on gravity for the walking player (2 = snappy arcade jumps, 1 = realistic).
    pub player_gravity_scale: f32,
    /// Air and water slow moving things down (terminal velocity, decaying low orbits).
    pub air_drag: bool,
    /// master switch for foot IK on entities with foot_ik (ik.rs)
    pub foot_ik: bool,
    /// towns and cities get their people, road network and traffic by themselves (city_life.rs)
    pub city_life: bool,
    /// the player's body ragdolls after a fall from this many metres (third person; 0 = never)
    pub ragdoll_fall_height: f32,
    /// a vehicle this fast (m/s) knocks a character down (0 = never)
    pub ragdoll_vehicle_speed: f32,
    /// a push that changes a powered rag doll's speed by this much (m/s) knocks it down (0 = never)
    pub ragdoll_knockdown: f32,
    /// contextual interactions: the interact prompt, automatic step-over and vault (interact/)
    pub char_interactions: bool,
    pub fog_density: f32,
    pub fog_falloff: f32,
    /// How much of the sky is cloud: 0 clear, 0.35 fair-weather cumulus, 1 overcast.
    pub cloud_cover: f32,
    /// How hard it rains: 0 dry, 1 a downpour. Rain falls, the ground is wet and the air thick.
    pub rain: f32,
    /// Weather changes by itself with the simulation clock (see `weather_at`): fronts come and go over hours.
    pub weather_auto: bool,
    /// Every place has its own weather, from its climate and the clock (see `weather.rs`): deserts clear, rain
    /// forests with afternoon storms, fronts drifting over the temperate belts, grey skies and snow in the cold.
    /// The camera's place sets cloud_cover, rain and snow every frame. Setting any of those by hand, or a weather
    /// preset other than 'regional', turns it off.
    pub weather_regional: bool,
    /// Season of the northern hemisphere (the south is half a year on, see `season_place`): 0 spring, 1 summer, 2 autumn, 3 winter; fractions blend and the value wraps (4 = spring).
    pub season: f32,
    /// The season follows the home planet round its orbit (see `season_at`): one cycle a year.
    pub season_auto: bool,
    /// How hard it snows: 0 none, 1 heavy snowfall.
    pub snow: f32,
    /// How much snow lies on the ground and on plants: 0 none, 1 everything open to the sky is white.
    pub snow_cover: f32,
    /// How fast snow builds up and melts (`weather::Snowpack`): 1 in minutes, 0 holds what lies.
    pub snow_speed: f32,
    /// How much lightning a storm carries: 0 none, 1 natural, 2 holds one flash on (for photographs).
    pub lightning: f32,
    /// How wet surfaces are: -1 follows the rain (they wet while it rains and dry slowly after, `Engine::wetness`),
    /// 0..1 holds that wetness whatever the weather.
    pub wetness: f32,
    /// Puddles form in the low spots of flat ground, roads and paving while surfaces are wet.
    pub puddles: bool,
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
    /// The look of the whole picture: one of `STYLES`. "photoreal" is the engine's own look.
    pub style: String,
    /// Camera rig: one of `VIEWS`. "first" is the player's own eyes.
    pub view: String,
    /// How far the camera stands from the player in the 2.5D views, metres.
    pub view_distance: f32,
    /// Third person: distance from the character's head back to the camera.
    pub cam_distance: f32,
    /// Third person: height of the point the camera orbits, as a fraction of the character's eye height (crouching lowers it).
    pub cam_height: f32,
    /// Third person: how far to the side of the head the camera sits (the shoulder_swap action picks the side).
    pub cam_shoulder: f32,
    /// Third person: camera distance while aiming.
    pub cam_aim_distance: f32,
    /// Third person: shoulder offset while aiming.
    pub cam_aim_shoulder: f32,
    /// Third person: vertical field of view while aiming (fov otherwise).
    pub cam_aim_fov: f32,
    /// Third person: extra field of view at full sprint (0 = off).
    pub cam_sprint_fov: f32,
    /// Third person: how long the camera takes to settle (height on steps and landings, shoulder swaps, field of view). 0 = rigid.
    pub cam_smoothing: f32,
    /// Third person: how far the view leads the character at full sprint.
    pub cam_lead: f32,
    /// Third person, gamepad: seconds without touching the look stick before the camera swings behind a moving character (0 = never).
    pub cam_recenter: f32,
    /// Third person: how much the camera moves like one held in the hand (0 = steady).
    pub cam_handheld: f32,
    /// Third person: lowest the camera can look (negative is down).
    pub cam_pitch_min: f32,
    /// Third person: highest the camera can look.
    pub cam_pitch_max: f32,
    /// Third person: walking pace (the walk action, or a lightly pushed stick).
    pub char_walk_speed: f32,
    /// Third person: the default pace with the stick pushed fully.
    pub char_run_speed: f32,
    /// Third person: sprint (the sprint or run action).
    pub char_sprint_speed: f32,
    /// Third person: moving crouched.
    pub char_crouch_speed: f32,
    /// Third person: fastest pace while aiming (0 = no limit).
    pub char_aim_speed: f32,
    /// Third person: how fast the character speeds up on the ground.
    pub char_accel: f32,
    /// Third person: how fast the character slows down and stops on the ground.
    pub char_decel: f32,
    /// Third person: steering in the air as a fraction of char_accel.
    pub char_air_control: f32,
    /// Third person: upward speed of a jump (with player_gravity_scale 2 about 0.8 m high).
    pub char_jump_speed: f32,
    /// Third person: how fast the character turns to face where it moves.
    pub char_turn_rate: f32,
    /// Third person: a jump still works this long after walking off an edge.
    pub char_coyote_time: f32,
    /// Third person: a jump pressed this long before landing happens on landing.
    pub char_jump_buffer: f32,
    /// Third person: steepest walkable ground; steeper slopes slide the character down.
    pub char_slope_limit: f32,
    /// Third person: eye height when crouched (the capsule shrinks with it).
    pub char_crouch_height: f32,
    /// Third person: pull the camera in when terrain, trees, rocks or entities block the view of the character.
    pub cam_collision: bool,
    /// -1 cool .. +1 warm.
    pub white_balance: f32,
    /// Temporal anti-aliasing.
    pub taa: bool,
    /// Ray-traced sun shadows on GPUs that can ray trace (raytrace.rs); ignored elsewhere.
    pub raytracing: bool,
    /// How far plants cast ray-traced shadows (m); beyond, the shadow cascades. Terrain is traced at any distance.
    pub rt_distance: f32,
    /// Angular diameter of the sun in degrees (0.53 for the real Sun): the width of traced penumbrae.
    pub sun_angle: f32,
    /// Global illumination from ray-traced light probes (rt.wgsl, gi_update.wgsl); needs `raytracing`.
    pub gi: bool,
    /// Light probes refreshed each frame (of 49,152 in three cascades around the camera).
    pub gi_probes: f32,
    /// How strong the bounced light of the GI is (1 = as traced).
    pub gi_bounce: f32,
    /// Most local lights (lamps, fires, headlights) shading a frame, nearest first; up to 4096.
    pub max_lights: f32,
    /// Bin the local lights into a grid of view clusters on the GPU so each pixel shades only the lights that reach
    /// it (lights.rs, light_clusters.wgsl). Off: every pixel loops over the 64 nearest.
    pub clustered_lights: bool,
    /// Shadows of local lights (lamps, street lights, torches, fires) that have `shadows` (local_shadows.rs): ray
    /// traced on GPUs that can, else from shadow maps.
    pub local_shadows: bool,
    /// With ray tracing: how many of the shadow-casting lights at each pixel, the brightest there, are shadowed (0..8).
    pub local_shadow_lights: f32,
    /// Without ray tracing: how many lights, the nearest, get shadow maps (0..8; 6 faces of 512 x 512 each).
    pub local_shadow_maps: f32,
    /// Largest side of a model's textures (pbr.rs), 256 to 8192.
    pub texture_size: f32,
    /// Memory for models' textures (MB); textures that would not fit load at a smaller size.
    pub texture_budget: f32,
    /// Block-compress model textures (BC7/BC5/BC4) where the GPU takes BC formats (pbr.rs, texcodec.rs).
    pub texture_compression: bool,
    /// Stream model textures' mip levels: small ones first, larger ones by size on screen (pbr.rs).
    pub texture_streaming: bool,
    /// See-through glass with refraction (car windows, bus shelters, glTF BLEND materials) in a pass after the
    /// opaque scene; off draws them as before (dark mirrors).
    pub glass_refraction: bool,
    /// Skin shading model (lighting.wgsl skin_diffuse): pre-integrated subsurface scattering and light through thin
    /// parts against the sun, for materials marked as skin.
    pub skin_sss: bool,
    /// Hair shading model (lighting.wgsl hair_spec): two shifted highlights along the strands and dithered cut-outs,
    /// for materials marked as hair or fur.
    pub hair_shading: bool,
    /// Clear coat (car paint) and sheen (cloth) layers of materials that have them (lighting.wgsl lit_layers).
    pub material_layers: bool,
    /// Re-render the second / third / fourth shadow cascade every n-th frame (1 = every frame).
    /// The first cascade is always current.
    pub shadow_update_near: u32,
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
    /// Leave out of the shadow cascades what casts no shadow the camera can see (shadows.rs CasterCull).
    pub shadow_caster_culling: bool,
    /// Keep each ground patch's vertices between frames instead of working them out again every frame.
    pub ground_cache: bool,
    /// draw on a thread of its own, beside the world's next step (render_ahead.rs)
    pub render_thread: bool,
    /// Draw entity meshes through GPU cluster (meshlet) culling (meshlets.rs) instead of one instanced draw per mesh.
    pub meshlets: bool,
    /// Trees smaller than this many pixels are thinned out and the rest enlarged (0 = off).
    pub tree_thin_pixels: f32,
    pub tree_thin_min_keep: f32,
    /// Entities smaller than this many pixels across are not drawn (they dissolve out just above it).
    pub entity_min_pixels: f32,
    /// Most entity instances drawn in a frame; past it the largest on screen are kept (src/ent_draw.rs).
    pub entity_budget: u32,
    /// Entities cast shadows only when at least this many pixels across on screen (and big enough in the cascade).
    pub entity_shadow_pixels: f32,
    /// Depth pre-pass for this many of the nearest vegetation LODs (0 = off): each pixel is shaded once.
    pub depth_prepass_lods: u32,
    /// Internal resolution as a fraction of the window (0.5 = half, 2.0 = supersampling).
    pub render_scale: f32,
    // animation
    /// Most vertices all animated glTF entities may have together (each holds its own copy on the GPU).
    pub animated_vertex_budget: u32,
    /// Simulate the cloth (skirts, coat tails, hems) and long hair of characters near the camera (cloth/).
    pub cloth: bool,
    /// Most cloth and hair particles simulated in one frame (nearest characters first).
    pub cloth_budget: u32,
    /// Characters within this distance (m) simulate their cloth and hair; it fades to plain skinning over the next quarter.
    pub cloth_distance: f32,
    /// Generated people near the camera blink, look about, breathe, and move their mouths when they talk (charlife/).
    pub character_life: bool,
    /// How far from the camera (m): expressions and speech to half of it, blinks and looks to all of it.
    pub character_life_distance: f32,
    /// Skin animated entities with a compute shader (off: on the CPU, the old way).
    pub gpu_skinning: bool,
    /// Animated entities farther than this (metres) get a new pose less often; 0 = every frame.
    pub anim_lod_distance: f32,
    /// How a frame rendered below the window's resolution reaches it: one of `UPSCALERS`.
    /// "taau" resolves the temporal history at the window's size, "dlss" hands the frame to NVIDIA DLSS
    /// (builds with the `dlss` feature on Vulkan; otherwise TAAU), "off" stretches the picture.
    pub upscaler: String,
    /// Spatiotemporal denoiser for the ray-traced sun shadows (denoise.rs): accumulate, then filter by edges.
    pub rt_denoise: bool,
    /// Ray-traced reflections on glossy surfaces (wet streets, puddles, glass, car paint, metal, water): rt.wgsl.
    pub rt_reflections: bool,
    /// Surfaces rougher than this keep the sky alone in their reflection (0..1).
    pub rt_reflection_roughness: f32,
    /// How far from the camera surfaces trace their reflection (m); the presets set it.
    pub rt_reflection_distance: f32,
    /// The plants show in ray-traced reflections (their leaf cards cut out by texture).
    pub rt_reflection_plants: bool,
    /// The clouds cast moving shadows on the ground, plants, entities, water and the mist (cloudshadow.rs).
    pub cloud_shadows: bool,
    /// Texels on a side of the cloud shadow map (it covers 24 km round the camera).
    pub cloud_shadow_resolution: u32,
    /// HDR output to the window: one of `HDR_OUTPUTS`. "auto" uses HDR when the display offers it and is in HDR mode.
    pub hdr_output: String,
    /// The brightest the picture gets on an HDR display (nits; 0 = what the display reports).
    pub hdr_peak_nits: f32,
    /// How bright white paper, menus and HUD text are on an HDR display (nits; 0 = the system's SDR white level).
    pub hdr_paper_white: f32,
    // output
    pub msaa: u32,
    pub fov: f32,
    pub vsync: bool,
    pub hud: bool,
    /// Size of the game's HUD and minimap (1 = as designed).
    pub hud_scale: f32,
    /// Size of dialogue and subtitles.
    pub subtitle_scale: f32,
    /// Strength of gamepad rumble (0 = off).
    pub rumble: f32,
    // sound
    pub volume: f32,
    pub volume_ambience: f32,
    pub volume_effects: f32,
    pub volume_music: f32,
    pub volume_ui: f32,
    pub volume_dialogue: f32,
    pub volume_vehicles: f32,
    /// place sounds for headphones (a head between the ears) instead of loudspeakers
    pub headphones: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 1337,
            planet_radius: 320_000.0,
            world_size: 80_000.0,
            water_level: 40.0,
            tree_distance: 5000.0,
            ground_distance: 220.0,
            world_streaming: true,
            cell_size: 256.0,
            stream_radius: 1500.0,
            stream_lookahead_s: 4.0,
            world_memory_mb: 512.0,
            live_entity_budget: 60_000,
            stream_apply_per_frame: 20_000,
            interior_radius: 80.0,
            grass_distance: 55.0,
            lod0: 45.0,
            lod1: 170.0,
            lod2: 600.0,
            canopy_height: 1.0,
            world_year: 2025.0,
            technology: -1.0,
            time_of_day: 9.5,
            time_scale: 1.0,
            day_length_minutes: 0.0,
            gravity_scale: 1.0,
            player_gravity_scale: 2.0,
            air_drag: true,
            foot_ik: true,
            city_life: true,
            ragdoll_fall_height: 8.0,
            ragdoll_vehicle_speed: 4.0,
            ragdoll_knockdown: 2.5,
            char_interactions: true,
            fog_density: 0.00005,
            fog_falloff: 0.0018,
            cloud_cover: 0.35,
            rain: 0.0,
            weather_auto: false,
            weather_regional: true,
            season: 1.0,
            season_auto: false,
            snow: 0.0,
            snow_cover: 0.0,
            snow_speed: 1.0,
            lightning: 1.0,
            wetness: -1.0,
            puddles: true,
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
            sharpen: 0.4,
            vignette: 0.25,
            exposure_speed: 1.5,
            tonemap: "agx".into(),
            style: "photoreal".into(),
            view: "first".into(),
            view_distance: 45.0,
            cam_distance: 3.4,
            cam_height: 0.95,
            cam_shoulder: 0.55,
            cam_aim_distance: 1.9,
            cam_aim_shoulder: 0.75,
            cam_aim_fov: 50.0,
            cam_sprint_fov: 6.0,
            cam_smoothing: 0.12,
            cam_lead: 0.45,
            cam_recenter: 1.2,
            cam_handheld: 0.0,
            cam_pitch_min: -70.0,
            cam_pitch_max: 60.0,
            char_walk_speed: 1.7,
            char_run_speed: 4.2,
            char_sprint_speed: 7.0,
            char_crouch_speed: 1.6,
            char_aim_speed: 2.6,
            char_accel: 18.0,
            char_decel: 22.0,
            char_air_control: 0.25,
            char_jump_speed: 5.6,
            char_turn_rate: 720.0,
            char_coyote_time: 0.15,
            char_jump_buffer: 0.15,
            char_slope_limit: 48.0,
            char_crouch_height: 1.15,
            cam_collision: true,
            white_balance: 0.15,
            taa: true,
            raytracing: true,
            rt_distance: 250.0,
            sun_angle: 0.53,
            gi: true,
            gi_probes: 2048.0,
            gi_bounce: 2.0,
            max_lights: 2048.0,
            clustered_lights: true,
            local_shadows: true,
            local_shadow_lights: 4.0,
            local_shadow_maps: 4.0,
            texture_size: 4096.0,
            texture_budget: 2048.0,
            texture_compression: true,
            texture_streaming: true,
            glass_refraction: true,
            skin_sss: true,
            hair_shading: true,
            material_layers: true,
            shadow_update_near: 2,
            shadow_update_mid: 2,
            shadow_update_far: 4,
            shadow_lod_bias: 1.0,
            shadow_far_lod_bias: 2.5,
            shadow_min_texels: 2.0,
            lod_jitter: 0.12,
            occlusion_culling: true,
            shadow_caster_culling: true,
            ground_cache: true,
            render_thread: true,
            meshlets: false,
            tree_thin_pixels: 4.0,
            tree_thin_min_keep: 0.08,
            entity_min_pixels: 1.5,
            entity_budget: 131_072,
            entity_shadow_pixels: 3.0,
            depth_prepass_lods: 3,
            render_scale: 1.0,
            animated_vertex_budget: 4_500_000,
            cloth: true,
            cloth_budget: 40_000,
            cloth_distance: 15.0,
            character_life: true,
            character_life_distance: 25.0,
            gpu_skinning: true,
            anim_lod_distance: 60.0,
            upscaler: "taau".into(),
            rt_denoise: true,
            rt_reflections: true,
            rt_reflection_roughness: 0.35,
            rt_reflection_distance: 150.0,
            rt_reflection_plants: true,
            cloud_shadows: true,
            cloud_shadow_resolution: 512,
            hdr_output: "auto".into(),
            hdr_peak_nits: 1000.0,
            hdr_paper_white: 200.0,
            msaa: 4,
            fov: 70.0,
            vsync: false,
            hud: true,
            hud_scale: 1.0,
            subtitle_scale: 1.0,
            rumble: 1.0,
            volume: 0.8,
            volume_ambience: 1.0,
            volume_effects: 1.0,
            volume_music: 0.7,
            volume_ui: 0.6,
            volume_dialogue: 1.0,
            volume_vehicles: 0.9,
            headphones: false,
        }
    }
}

impl Settings {
    /// Quality presets. They set view distances, LOD distances (metres at 1440p / 70 degrees,
    /// scaled with the actual pixel size), shadows, far thinning and anti-aliasing; everything
    /// else is left alone. Costs on an RTX 4090 are listed in the README.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        // (trees, ground, grass, lod0, lod1, lod2, shadow res, shadow distance, msaa, thin pixels)
        let p: (f32, f32, f32, f32, f32, f32, u32, f32, u32, f32) = match name {
            "low" => (1500.0, 110.0, 25.0, 25.0, 90.0, 300.0, 1024, 300.0, 1, 5.0),
            "medium" => (3000.0, 160.0, 40.0, 35.0, 130.0, 450.0, 2048, 500.0, 4, 4.0),
            "high" => (5000.0, 220.0, 55.0, 45.0, 170.0, 600.0, 2048, 700.0, 4, 4.0),
            "ultra" => (10000.0, 320.0, 80.0, 70.0, 260.0, 1000.0, 4096, 1000.0, 4, 5.0),
            "extreme" => (16000.0, 400.0, 100.0, 90.0, 340.0, 1300.0, 4096, 1400.0, 4, 5.0),
            _ => return false,
        };
        self.tree_distance = p.0;
        self.ground_distance = p.1;
        self.grass_distance = p.2;
        self.lod0 = p.3;
        self.lod1 = p.4;
        self.lod2 = p.5;
        self.shadow_resolution = p.6;
        self.shadow_distance = p.7;
        self.msaa = p.8;
        self.tree_thin_pixels = p.9;
        self.rt_distance = match name {
            "low" => 80.0,
            "medium" => 150.0,
            "high" => 250.0,
            "ultra" => 400.0,
            _ => 600.0,
        };
        self.rt_reflection_distance = match name {
            "low" => 60.0,
            "medium" => 100.0,
            "high" => 150.0,
            "ultra" => 250.0,
            _ => 400.0,
        };
        self.gi_probes = match name {
            "low" => 512.0,
            "medium" => 1024.0,
            "high" => 2048.0,
            "ultra" => 4096.0,
            _ => 8192.0,
        };
        self.cloud_shadow_resolution = match name {
            "low" => 256,
            "medium" | "high" => 512,
            _ => 1024,
        };
        self.max_lights = match name {
            "low" => 512.0,
            "medium" => 1024.0,
            "high" => 2048.0,
            _ => 4096.0,
        };
        (self.local_shadow_lights, self.local_shadow_maps) = match name {
            "low" => (1.0, 1.0),
            "medium" => (2.0, 2.0),
            "high" => (4.0, 4.0),
            _ => (8.0, 8.0),
        };
        (self.texture_size, self.texture_budget) = match name {
            "low" => (1024.0, 512.0),
            "medium" => (2048.0, 1024.0),
            "high" => (4096.0, 2048.0),
            "ultra" => (8192.0, 4096.0),
            _ => (8192.0, 6144.0),
        };
        true
    }

    /// Physics presets (see `PHYSICS_PRESETS`). They set gravity scales, drag and the pace of time.
    pub fn apply_physics_preset(&mut self, name: &str) -> bool {
        let (player_gravity, drag, day_minutes) = match name {
            "realistic" => (1.0, true, 0.0),
            "arcade" => (2.0, false, 20.0),
            _ => return false,
        };
        self.gravity_scale = 1.0;
        self.player_gravity_scale = player_gravity;
        self.air_drag = drag;
        self.time_scale = 1.0;
        self.day_length_minutes = day_minutes;
        true
    }

    /// Weather presets (see `WEATHER_PRESETS`). They set cloud cover, rain, fog and wind together.
    pub fn apply_weather_preset(&mut self, name: &str) -> bool {
        let (cover, rain, fog, wind) = match name {
            "clear" => (0.05, 0.0, 0.00003, 0.7),
            "fair" => (0.35, 0.0, 0.00005, 1.0),
            "cloudy" => (0.65, 0.0, 0.00006, 1.2),
            "overcast" => (1.0, 0.0, 0.00010, 1.2),
            "drizzle" => (1.0, 0.25, 0.00020, 1.0),
            "rain" => (1.0, 0.6, 0.00030, 1.6),
            "storm" => (1.0, 1.0, 0.00045, 3.5),
            "fog" => (0.5, 0.0, 0.0085, 0.4),
            "snow" => (1.0, 0.0, 0.00040, 0.8),
            "blizzard" => (1.0, 0.0, 0.0030, 3.5),
            // weather that changes by itself: the engine sets the four values from the clock every frame
            "changing" => {
                self.weather_auto = true;
                self.weather_regional = false;
                return true;
            }
            // every place its own weather (the default)
            "regional" => {
                self.weather_auto = false;
                self.weather_regional = true;
                return true;
            }
            _ => return false,
        };
        self.weather_auto = false;
        self.weather_regional = false;
        (self.snow, self.snow_cover) = match name {
            // (it builds up on the ground by itself, `weather::Snowpack`)
            "snow" => (0.55, 0.0),
            "blizzard" => (1.0, 0.0),
            _ => (0.0, 0.0),
        };
        self.cloud_cover = cover;
        self.rain = rain;
        self.fog_density = fog;
        self.wind = wind;
        true
    }

    /// With `weather_auto`, read the weather for this moment of the simulation clock into the settings.
    pub fn apply_weather_clock(&mut self, days: f64, seed: u32) {
        if !self.weather_auto {
            return;
        }
        let (cover, rain, fog, wind) = weather_at(days, seed);
        self.cloud_cover = cover;
        self.rain = rain;
        self.fog_density = fog;
        self.wind = wind;
    }

    /// With `season_auto`, read the season for this moment of the simulation clock (`utime`, seconds) into
    /// the settings. `year` is the home planet's year in seconds. Snow is not touched.
    pub fn apply_season_clock(&mut self, utime: f64, year: f64) {
        if self.season_auto {
            self.season = season_at(utime, year);
        }
    }

    /// The `season` console command and its names: a season, `auto`, or a number (which wraps).
    pub fn apply_season(&mut self, name: &str) -> bool {
        if name == "auto" {
            self.season_auto = true;
            return true;
        }
        let v = match SEASONS.iter().position(|s| *s == name) {
            Some(i) => i as f32,
            None => match name.parse::<f32>() {
                Ok(x) if x.is_finite() => x.rem_euclid(4.0),
                _ => return false,
            },
        };
        self.season_auto = false;
        self.season = v;
        true
    }

    /// Set a field by name from a JSON value (used by console + API).
    pub fn set_field(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        if key == "weather" {
            let name = value.as_str().unwrap_or("");
            return if self.apply_weather_preset(name) { Ok(()) } else { Err(format!("unknown weather '{name}' ({})", WEATHER_PRESETS.join(", "))) };
        }
        let mut obj = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let map = obj.as_object_mut().unwrap();
        if !map.contains_key(key) {
            return Err(format!("unknown setting '{key}'"));
        }
        let value = match (key, value.as_str()) {
            ("view", Some(v)) => serde_json::Value::String(view_alias(v).to_string()),
            _ => value,
        };
        map.insert(key.to_string(), value);
        let t: Settings = serde_json::from_value(obj).map_err(|e| format!("bad value for {key}: {e}"))?;
        if !STYLES.contains(&t.style.as_str()) {
            return Err(format!("no style called '{}' (choices: {})", t.style, STYLES.join(", ")));
        }
        if !VIEWS.contains(&t.view.as_str()) {
            return Err(format!("no view called '{}' (choices: {})", t.view, VIEWS.join(", ")));
        }
        if !UPSCALERS.contains(&t.upscaler.as_str()) {
            return Err(format!("no upscaler called '{}' (choices: {})", t.upscaler, UPSCALERS.join(", ")));
        }
        if !HDR_OUTPUTS.contains(&t.hdr_output.as_str()) {
            return Err(format!("no hdr_output called '{}' (choices: {})", t.hdr_output, HDR_OUTPUTS.join(", ")));
        }
        *self = t;
        Ok(())
    }
}

// ---------------------------------------------------------------- metadata
//
// One row per setting: type, range, scope and a one-line doc. `describe_settings`,
// validation (`set_field`, `sanitize`) and the pause menu all read this table, so
// they cannot drift apart. A field without a row still works (no range check) and
// is reported as undocumented by `describe()`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Part of the world/scene (seed, time of day, fog...). Saved with scenes.
    World,
    /// Quality level; set by presets and kept in the user's settings file.
    Quality,
    /// Display preference; kept in the user's settings file.
    Display,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::World => "world",
            Scope::Quality => "quality",
            Scope::Display => "display",
        }
    }
}

pub struct SettingInfo {
    pub key: &'static str,
    pub min: f64,
    pub max: f64,
    /// If not empty, the value must be one of these.
    pub choices: &'static [f64],
    pub unit: &'static str,
    pub scope: Scope,
    /// false = takes effect after a restart.
    pub live: bool,
    pub doc: &'static str,
}

const fn info(key: &'static str, min: f64, max: f64, unit: &'static str, scope: Scope, doc: &'static str) -> SettingInfo {
    SettingInfo { key, min, max, choices: &[], unit, scope, live: true, doc }
}

pub const SETTING_INFO: &[SettingInfo] = &[
    info("seed", 0.0, u32::MAX as f64, "", Scope::World, "World seed. Changing it generates a different world."),
    info("planet_radius", 2000.0, 1.0e8, "m", Scope::World, "Radius of the home planet of the default star system. Changing it rebuilds the universe."),
    info("world_size", 1000.0, 250_000.0, "m", Scope::World, "Flat-world size of old scenes; only used to re-base their heights when they are loaded onto the planet."),
    info("water_level", -1000.0, 5000.0, "m", Scope::World, "Sea level of the home planet, in metres above its datum radius."),
    info("tree_distance", 100.0, 20_000.0, "m", Scope::Quality, "Radius in which individual trees are streamed. Memory grows with the square of this."),
    info("ground_distance", 16.0, 1000.0, "m", Scope::Quality, "Radius for ground cover (ferns, bushes, rocks)."),
    info("world_streaming", 0.0, 1.0, "", Scope::Quality, "World streaming: entities of cells far from the camera leave the live world for the world store (RAM, then disk) and come back as the camera nears, so a planet of towns costs only what is near. Off keeps every entity live."),
    info("cell_size", 32.0, 4096.0, "m", Scope::Quality, "Width of a world-streaming cell. Changing it brings every stored entity back and starts again with the new grid."),
    info("stream_radius", 100.0, 50_000.0, "m", Scope::Quality, "Cells within this distance of the camera are live. Clamped to at least ground_distance and at most tree_distance; unloading starts at 1.25 times it."),
    info("stream_lookahead_s", 0.0, 60.0, "s", Scope::Quality, "The streamer also loads the cells the camera will reach within this many seconds at its current speed, nearest and ahead first (a fast car loads the road ahead)."),
    info("world_memory_mb", 1.0, 1_000_000.0, "MB", Scope::Quality, "RAM for the entities of unloaded cells. Past it the least recently used cells are written to cache/world/ and read back on demand."),
    info("live_entity_budget", 100.0, 10_000_000.0, "", Scope::Quality, "Most live entities. When the cells in the stream radius hold more, the live radius shrinks (get_state world.budget_limited) and grows back when there is room."),
    info("stream_apply_per_frame", 1.0, 10_000_000.0, "", Scope::Quality, "Most entities brought live per frame (whole cells, at least one a frame), so arriving in a town does not stall a frame."),
    info("interior_radius", 5.0, 5000.0, "m", Scope::Quality, "Interiors (entities with interior set, such as plan_building's rooms and furniture) are kept in their own layer of cells and are live only within this distance of their building (or inside it), whatever the stream radius; they unload at 1.25 times it."),
    info("grass_distance", 0.0, 300.0, "m", Scope::Quality, "Radius for grass tufts. 0 turns grass off."),
    info("lod0", 1.0, 2000.0, "m", Scope::Quality, "Distance up to which trees use the full-detail mesh."),
    info("lod1", 1.0, 5000.0, "m", Scope::Quality, "Distance up to which trees use the reduced mesh."),
    info("lod2", 1.0, 20_000.0, "m", Scope::Quality, "Distance up to which trees use the simplified mesh; impostor cards beyond."),
    info("canopy_height", 0.0, 5.0, "x", Scope::World, "Height multiplier for the far canopy layer."),
    info("world_year", -10000.0, 3000.0, "", Scope::World, "The world's time period as a calendar year (negative = BCE, default 2025). Towns, roads, ports, airports and industry planned from now on belong to it, unless a call names its own era or year. What already stands does not change. See the technology tool."),
    info("technology", -1.0, 10.0, "", Scope::World, "The world's technology level: 0 stone age, 2 paved roads, 4 ocean sailing, 5 railways, 6 airfields and motor roads, 7 jets and motorways, 7.3 container ports, 9 driverless freight, 10 spaceflight. It decides what can be built at all. -1 (default) follows world_year; set it to make a world ahead of or behind its time."),
    info("time_of_day", 0.0, 24.0, "h", Scope::World, "Hour of the day at the home planet's spawn site, 0-24: reads the simulation clock, and setting it moves the clock within the current day. Values outside wrap around."),
    info("time_scale", -100_000.0, 100_000.0, "x", Scope::World, "Speed of the simulation clock (spin and orbits of every body). 1 = running, 0 freezes the sky, 60 = sixty times faster."),
    info("day_length_minutes", 0.0, 100_000.0, "min", Scope::World, "Real minutes that one day on the home planet takes at time_scale 1, for example 20. 0 = real time: as long as the planet really takes to turn (24 hours on Terra)."),
    info("gravity_scale", 0.0, 100.0, "x", Scope::World, "Multiplier on all gravity. 1 = what the masses of the bodies give."),
    info("player_gravity_scale", 0.0, 100.0, "x", Scope::World, "Extra multiplier on gravity for the walking player: 2 gives firm arcade jumps (default), 1 is realistic."),
    info("air_drag", 0.0, 1.0, "", Scope::World, "Air and water slow moving things down: terminal velocity when falling, low orbits decay. false = no drag from air (water still resists)."),
    info("city_life", 0.0, 1.0, "", Scope::World, "Towns and cities come alive by themselves (on by default): when what plan_settlement or plan_city builds stands, or a scene with it is loaded, people move in, the streets get lanes, lights and crossings, and traffic starts. false = only what you ask for with populate_district, road_network_build and traffic_start."),
    info("ragdoll_fall_height", 0.0, 1000.0, "m", Scope::World, "Third person: the player's body goes limp (a rag doll) after a fall from this height, then gets up. 0 = never."),
    info("ragdoll_vehicle_speed", 0.0, 100.0, "m/s", Scope::World, "A vehicle faster than this that hits a character (the player in third person, humanoid glTF entities) knocks it down as a rag doll. 0 = never."),
    info("ragdoll_knockdown", 0.0, 50.0, "m/s", Scope::World, "A push (ragdoll impulse) that changes a powered rag doll's speed by more than this knocks it down into a full rag doll. 0 = never."),
    info("char_interactions", 0.0, 1.0, "", Scope::World, "Contextual interactions: the {interact} prompt near doors, seats, vehicles, pickups and people, and stepping over or vaulting low obstacles in third person."),
    info("foot_ik", 0.0, 1.0, "", Scope::World, "Foot IK for entities that ask for it (entity field foot_ik): feet stand on the ground and props under them, turned to the slope, hips lowered, no foot sliding. false turns it off everywhere."),
    info("fog_density", 0.0, 0.01, "1/m", Scope::World, "Fog density at ground level."),
    info("fog_falloff", 0.0, 1.0, "1/m", Scope::World, "How fast fog thins with height."),
    info("cloud_cover", 0.0, 1.0, "", Scope::World, "How much of the sky is cloud: 0 clear, 0.35 fair-weather cumulus (default), 1 overcast, which also hides the sun and greys the light."),
    info("weather_regional", 0.0, 1.0, "", Scope::World, "Every place has its own weather from its climate and the clock (on by default): deserts mostly clear, rainforest with showers and afternoon storms, fronts drifting over the temperate lands, grey skies over taiga and tundra with snow in the cold season. The place you stand in sets cloud_cover, rain and snow every frame. Setting cloud_cover, rain or snow yourself, or a weather preset, turns it off and that weather covers the planet; the preset 'regional' turns it back on."),
    info("weather_auto", 0.0, 1.0, "", Scope::World, "Weather changes by itself as the clock runs: fair spells, cloud building, rain and storms with rising wind, morning fog. It then sets cloud_cover, rain, fog_density and wind every frame. The weather preset 'changing' turns it on; any other preset turns it off."),
    info("season", 0.0, 4.0, "", Scope::World, "Season of the northern hemisphere: 0 spring, 1 summer (default), 2 autumn, 3 winter; the south is half a year on, and in warm country the seasons fade out (the tropics have a dry season instead, when the savanna goes to straw). Fractions blend (2.6 = late autumn, leaves falling) and values outside wrap round (4 = spring). Broadleaf trees and shrubs leaf out, turn colour tree by tree and stand bare in winter; conifers, palms and desert plants stay green; grass goes from fresh green to straw; in winter snow lies where it is cold enough and comes further down the mountains. Weather snow is separate (snow, snow_cover)."),
    info("season_auto", 0.0, 1.0, "", Scope::World, "The season follows the home planet round its orbit: one cycle of spring, summer, autumn, winter a year, midsummer on day 0 of the clock. It then sets season every frame; snow and snow_cover are left alone."),
    info("snow", 0.0, 1.0, "", Scope::World, "How hard it snows: 0 none, 1 heavy snowfall. Flakes drift with the wind and the air thickens. It builds up on the ground, roofs, cars and trees within minutes and melts where it is not freezing (snow_speed). The weather presets snow and blizzard set it with cloud, fog and wind."),
    info("snow_cover", 0.0, 1.0, "", Scope::World, "Snow that lies whatever the weather: 0 (default) only what has fallen, 1 everything open to the sky is white. Setting it also sets what lies now (0 clears it). Thin cover whitens flat open ground first; steep and sheltered places stay bare longest."),
    info("snow_speed", 0.0, 100.0, "x", Scope::World, "How fast snow builds up and melts. 1: heavy snowfall lays two centimetres a minute, so the ground is white within a few minutes, and it thaws over a quarter of an hour or more where it is not freezing, faster in sun and rain. 0 holds what lies. get_sky shows the depth under weather.snow_lying."),
    info("lightning", 0.0, 2.0, "", Scope::World, "How much lightning heavy rain carries: 0 none, 1 natural (a strike every several seconds in a storm, with restrikes), 2 holds one flash on so a screenshot can catch it."),
    info("rain", 0.0, 1.0, "", Scope::World, "How hard it rains: 0 dry, 1 a downpour. Rain falls, open ground is wet and shiny and the air is thick. Use with cloud_cover near 1, or set both with the weather preset."),
    info("wetness", -1.0, 1.0, "", Scope::World, "How wet surfaces are. -1 (default) follows the rain: open surfaces wet over a minute or two of rain (sooner in a downpour) and dry over a quarter of an hour or more after it stops, faster in sun and wind. Porous stone, brick and soil darken most; smooth surfaces get a glossy film of water. 0..1 holds that wetness whatever the weather (1 = soaked, with puddles)."),
    info("puddles", 0.0, 1.0, "", Scope::World, "Puddles in the low spots of flat ground, roads, cobbles and paving while surfaces are wet (wetness above about a third): near-mirror water reflecting the sky and the scene (ray traced near the camera where the GPU can), with rings from raindrops while it rains."),
    info("exposure", 0.01, 20.0, "x", Scope::World, "Exposure multiplier before tone mapping."),
    info("saturation", 0.0, 3.0, "x", Scope::World, "Colour saturation. 1 is neutral."),
    info("wind", 0.0, 10.0, "x", Scope::World, "Wind strength: vegetation sway and gusts, the sea's chop and whitecaps, the height of the swell and of the surf."),
    info("shadow_resolution", 512.0, 8192.0, "px", Scope::Quality, "Size of each shadow cascade."),
    info("shadow_distance", 10.0, 5000.0, "m", Scope::Quality, "How far shadows reach."),
    info("shadow_strength", 0.0, 1.0, "", Scope::Quality, "0 = no shadows, 1 = full shadows."),
    info("ao", 0.0, 2.0, "x", Scope::Quality, "Screen-space ambient occlusion strength. 0 turns it off."),
    info("sky_occlusion", 0.0, 1.0, "x", Scope::Quality, "Soft ambient shade under trees from a top-down map of the canopy. 0 turns the map off."),
    info("bounce", 0.0, 4.0, "x", Scope::Quality, "Screen-space bounce light strength."),
    info("mist", 0.0, 0.05, "1/m", Scope::World, "Mist density near the ground; it catches sun shafts. 0 turns volumetric light off."),
    info("bloom", 0.0, 0.3, "x", Scope::Display, "Glow around very bright areas."),
    info("contrast", 0.5, 2.0, "x", Scope::Display, "Image contrast. 1 is neutral; above 1 is a smooth film-style curve."),
    info("sharpen", 0.0, 1.0, "x", Scope::Display, "Sharpening after anti-aliasing."),
    info("vignette", 0.0, 1.0, "x", Scope::Display, "Darkening towards the corners."),
    info("exposure_speed", 0.05, 20.0, "1/s", Scope::Display, "How fast the automatic exposure adapts."),
    info("view", 0.0, 0.0, "", Scope::World, "Camera rig: \"first\" (the player's eyes, default), \"third\" (over the shoulder of the player's character: see docs/CHARACTER.md; \"1p\" and \"3p\" are accepted too), \"iso\" (2.5D, looking down at an angle from behind the player), \"top\" (straight down) or \"side\" (side-scroller). Saved with scenes and save games, so a game picks its camera. Mouse and movement keys work as before."),
    info("cam_distance", 0.5, 20.0, "m", Scope::World, "Third person: distance from the character's head back to the camera."),
    info("cam_height", 0.2, 1.6, "x", Scope::World, "Third person: height of the point the camera orbits, as a fraction of the character's eye height (crouching lowers it)."),
    info("cam_shoulder", 0.0, 3.0, "m", Scope::World, "Third person: how far to the side of the head the camera sits (the shoulder_swap action picks the side)."),
    info("cam_aim_distance", 0.3, 10.0, "m", Scope::World, "Third person: camera distance while aiming."),
    info("cam_aim_shoulder", 0.0, 3.0, "m", Scope::World, "Third person: shoulder offset while aiming."),
    info("cam_aim_fov", 10.0, 120.0, "deg", Scope::World, "Third person: vertical field of view while aiming (fov otherwise)."),
    info("cam_sprint_fov", 0.0, 30.0, "deg", Scope::World, "Third person: extra field of view at full sprint (0 = off)."),
    info("cam_smoothing", 0.0, 1.0, "s", Scope::World, "Third person: how long the camera takes to settle (height on steps and landings, shoulder swaps, field of view). 0 = rigid."),
    info("cam_lead", 0.0, 3.0, "m", Scope::World, "Third person: how far the view leads the character the way it runs, at full sprint (0 = off)."),
    info("cam_recenter", 0.0, 20.0, "s", Scope::World, "Third person with a gamepad: seconds without touching the look stick before the camera swings round behind a moving character (0 = never; the mouse never does)."),
    info("cam_handheld", 0.0, 1.0, "x", Scope::World, "Third person: how much the camera moves like one held in the hand (0 = steady, the default)."),
    info("cam_pitch_min", -89.0, 0.0, "deg", Scope::World, "Third person: lowest the camera can look (negative is down)."),
    info("cam_pitch_max", 0.0, 89.0, "deg", Scope::World, "Third person: highest the camera can look."),
    info("char_walk_speed", 0.1, 30.0, "m/s", Scope::World, "Third person: walking pace (the walk action, or a lightly pushed stick)."),
    info("char_run_speed", 0.1, 30.0, "m/s", Scope::World, "Third person: the default pace with the stick pushed fully."),
    info("char_sprint_speed", 0.1, 40.0, "m/s", Scope::World, "Third person: sprint (the sprint or run action)."),
    info("char_crouch_speed", 0.1, 20.0, "m/s", Scope::World, "Third person: moving crouched."),
    info("char_aim_speed", 0.0, 30.0, "m/s", Scope::World, "Third person: fastest pace while aiming (0 = no limit)."),
    info("char_accel", 0.5, 200.0, "m/s2", Scope::World, "Third person: how fast the character speeds up on the ground."),
    info("char_decel", 0.5, 200.0, "m/s2", Scope::World, "Third person: how fast the character slows down and stops on the ground."),
    info("char_air_control", 0.0, 1.0, "x", Scope::World, "Third person: steering in the air as a fraction of char_accel."),
    info("char_jump_speed", 0.0, 30.0, "m/s", Scope::World, "Third person: upward speed of a jump (with player_gravity_scale 2 about 0.8 m high)."),
    info("char_turn_rate", 30.0, 5000.0, "deg/s", Scope::World, "Third person: how fast the character turns to face where it moves."),
    info("char_coyote_time", 0.0, 1.0, "s", Scope::World, "Third person: a jump still works this long after walking off an edge."),
    info("char_jump_buffer", 0.0, 1.0, "s", Scope::World, "Third person: a jump pressed this long before landing happens on landing."),
    info("char_slope_limit", 5.0, 89.0, "deg", Scope::World, "Third person: steepest walkable ground; steeper slopes slide the character down."),
    info("char_crouch_height", 0.5, 1.72, "m", Scope::World, "Third person: eye height when crouched (the capsule shrinks with it)."),
    info("cam_collision", 0.0, 1.0, "", Scope::World, "Third person: pull the camera in when terrain, tree trunks, rocks or entities get between it and the character, and ease back out after."),
    info("view_distance", 5.0, 2000.0, "m", Scope::Display, "Distance from the camera to the player in the iso, top and side views."),
    info("tonemap", 0.0, 0.0, "", Scope::Display, "Tone curve: \"agx\" (filmic, default) or \"aces\"."),
    info("style", 0.0, 0.0, "", Scope::Display, "Art style of the whole picture: \"photoreal\" (default), \"toon\", \"lowpoly\", \"pixel\", \"sketch\" or \"painterly\". The world stays the same; only how it is drawn changes."),
    info("white_balance", -1.0, 1.0, "", Scope::Display, "Colour temperature: -1 cool, +1 warm."),
    info("taa", 0.0, 1.0, "", Scope::Quality, "Temporal anti-aliasing."),
    info("raytracing", 0.0, 1.0, "", Scope::Quality, "Ray-traced sun shadows on GPUs that can ray trace (RTX, Radeon RX 6000 and newer, Arc): soft edges as wide as the sun really makes them, contact shadows, leaves cut out exactly, and mountains shading valleys at any distance. Ignored on other GPUs, which keep the shadow cascades. get_state shows whether it is available. Start with AUTBOT_RAYTRACING=0 to keep it off the GPU entirely."),
    info("rt_distance", 0.0, 2000.0, "m", Scope::Quality, "How far plants and props cast ray-traced shadows; beyond, the shadow cascades take over (terrain is traced at any distance). The presets set it."),
    info("gi", 0.0, 1.0, "", Scope::Quality, "Global illumination on GPUs that can ray trace: the light of the sky and the sun bounced off the ground, the leaves and everything else, from 49,152 ray-traced light probes in three nested grids around the camera (2.5 m, 10 m and 40 m apart). Shade under trees turns green, sunlit ground lights what stands on it, overhangs and the undersides of things go dark. Needs raytracing; other GPUs keep the estimated sky light."),
    info("gi_probes", 64.0, 49152.0, "", Scope::Quality, "Light probes refreshed each frame. More reacts faster to moving light and moving fast; the presets set it (high 2048: every probe every 24 frames)."),
    info("max_lights", 0.0, 4096.0, "", Scope::Quality, "Most local lights (lamps, street lights, signs, fires, headlights) that shade a frame, those whose reach comes nearest the view first. With clustered_lights each pixel shades only the lights that reach it, so thousands cost little more than dozens. The presets set it (low 512, medium 1024, high 2048, ultra and extreme 4096)."),
    info("local_shadows", 0.0, 1.0, "", Scope::Quality, "Shadows of local lights that cast them (street lights, lamps, lanterns, torches, spots, camp fires and fires; not candles, neon or headlights; set_light {shadows}). On GPUs that ray trace (with raytracing on), one ray a pixel to a random point of the light for the brightest few lights at each pixel (local_shadow_lights), against the ground, the entities and the plants, with soft edges from the light's size. Elsewhere, shadow maps for the nearest few lights (local_shadow_maps): the ground and the entities cast, plants do not."),
    info("local_shadow_lights", 0.0, 8.0, "", Scope::Quality, "With ray tracing: how many shadow-casting lights at each pixel, the brightest there, are shadowed; the rest light it unshadowed. Each costs a ray a pixel. The presets set it (low 1, medium 2, high 4, ultra and extreme 8)."),
    info("local_shadow_maps", 0.0, 8.0, "", Scope::Quality, "Without ray tracing: how many shadow-casting lights, the nearest in view, get shadow maps (six 512 x 512 faces each, one for a spot of up to 150 degrees). Maps are drawn again only when the light or an entity in its reach moves, at most 12 faces a frame, and each every 60 frames anyway. The presets set it (low 1, medium 2, high 4, ultra and extreme 8)."),
    info("clustered_lights", 0.0, 1.0, "", Scope::Quality, "Sort the local lights into a grid of 16 x 9 screen tiles and 24 depth slices on the GPU each frame, so every pixel loops over only the lights that can reach it. Off: every pixel loops over the 64 nearest lights (the old way)."),
    info("gi_bounce", 0.0, 4.0, "x", Scope::World, "How strong the light bounced by the global illumination is: 1 is the light the rays bring back, which leaves the shade of dense woods very dark because it misses some of the light that scatters about inside the crowns; the default 2 brings that back, as grey light at the bounce's brightness (so leaves and grass do not tint the shade twice as green)."),
    info("texture_size", 256.0, 8192.0, "px", Scope::Quality, "Largest side of the textures of models and vehicles (base colour, normal, roughness, metal, occlusion, emissive maps), drawn per pixel with mip maps on GPUs with texture arrays. Up to 8192 (8K). Textures stream in after a model loads; until then its baked vertex colours stand in. Changing it reloads them. The presets set it (low 1K, medium 2K, high 4K, ultra and extreme 8K)."),
    info("texture_budget", 64.0, 32768.0, "MB", Scope::Quality, "GPU memory for the textures of models and vehicles. A texture that would not fit is loaded at half the size, and again, until it does. The presets set it (512 MB to 6 GB)."),
    info("texture_compression", 0.0, 1.0, "", Scope::Quality, "Block-compress the textures of models and vehicles where the GPU takes BC formats (desktop GPUs): colour maps to BC7, normal maps to BC5, one-channel maps to BC4, a quarter to an eighth of the memory of RGBA8 (an 8K map with its mips is about 85 MB instead of 341 MB). DDS files in a BC format go up as they are. Encoded textures are kept in cache/pbr/ so the next load is instant. Changing it reloads them."),
    info("texture_streaming", 0.0, 1.0, "", Scope::Quality, "Stream the mip levels of model textures: every texture gets its small levels (256 px and below) first, then larger levels a level at a time, the models largest on screen first; within texture_budget the top levels of textures not seen for a while are dropped first. false = each texture's levels go up all at once."),
    info("skin_sss", 0.0, 1.0, "", Scope::Quality, "Skin shading for materials marked as skin (glTF material named *skin*, KHR_materials_diffuse_transmission, or an entity with data {\"shading\": \"skin\"}): light scatters under the skin, so the terminator and shadow edges glow red on curved parts (nose, ears, lips), with two specular lobes, and thin parts (ears, fingers) glow red when the sun is behind them. Off: plain shading."),
    info("hair_shading", 0.0, 1.0, "", Scope::Quality, "Hair shading for materials marked as hair or fur (glTF material named *hair*, *fur* or *beard*, KHR_materials_anisotropy, or data {\"shading\": \"hair\"}): two highlights along the strands (a white one shifted to the tip, a coloured broader one to the root), light through the hair against the sun, and dithered cut-out edges that TAA smooths. Off: plain shading and hard cut-outs."),
    info("material_layers", 0.0, 1.0, "", Scope::Quality, "Layered materials: a clear coat (KHR_materials_clearcoat, car paint, data {\"shading\": \"clearcoat\"}) with its own sharp reflection over the base, a sheen (KHR_materials_sheen, velvet and cloth, data {\"shading\": \"cloth\"}) that lights the rim, and an entity's dirt layer (data {\"dirt\": 0..1}), all reacting to wetness. Off: plain shading."),
    info("glass_refraction", 0.0, 1.0, "", Scope::Quality, "See-through glass: car windows (showing the car's interior and the world behind), bus shelters, lantern glass and glTF materials with alphaMode BLEND are drawn in a pass after the opaque scene, bending what lies behind them by refraction, tinted by the glass's thickness and mirroring the sky by Fresnel. Building windows keep their rooms. Off draws that glass as dark mirrors as before."),
    info("sun_angle", 0.0, 10.0, "deg", Scope::World, "Angular diameter of the sun as seen from the ground, 0.53 for the real Sun. Wider gives softer ray-traced shadows; 0 gives hard ones."),
    info("shadow_update_near", 1.0, 16.0, "frames", Scope::Quality, "Re-render the second shadow cascade every n-th frame."),
    info("shadow_update_mid", 1.0, 16.0, "frames", Scope::Quality, "Re-render the third shadow cascade every n-th frame."),
    info("shadow_update_far", 1.0, 32.0, "frames", Scope::Quality, "Re-render the fourth shadow cascade every n-th frame."),
    info("shadow_lod_bias", 0.25, 8.0, "x", Scope::Quality, "Shadow caster detail: lower is more detailed."),
    info("shadow_far_lod_bias", 0.25, 16.0, "x", Scope::Quality, "Extra detail reduction for the farthest shadow cascade."),
    info("shadow_min_texels", 0.0, 32.0, "texels", Scope::Quality, "Casters smaller than this in the shadow map are skipped."),
    info("lod_jitter", 0.0, 0.5, "", Scope::Quality, "Random spread of each plant's LOD switch distance."),
    info("shadow_caster_culling", 0.0, 1.0, "", Scope::Quality, "Leave out of the shadow maps the trees and buildings whose shadow the camera cannot see."),
    info("occlusion_culling", 0.0, 1.0, "", Scope::Quality, "Skip vegetation hidden behind what was drawn last frame."),
    info("meshlets", 0.0, 1.0, "", Scope::Quality, "Draw buildings, props, vehicles and imported models through GPU cluster culling: each mesh is cut into clusters of up to 124 triangles, and a compute pass drops the clusters outside the view, facing away, hidden behind last frame's depth or between pixel centres before anything is drawn. The same picture; off draws each mesh with its own instanced call."),
    info("render_thread", 0.0, 1.0, "", Scope::Quality, "In the game window, draw each frame on a thread of its own while the main thread moves the world for the next one: the same picture, faster where the processor holds the frame up. Off: one after the other."),
    info("ground_cache", 0.0, 1.0, "", Scope::Quality, "Keep each ground patch's vertices between frames and refresh only the patches the camera has moved against, and the grass's tufts until the camera has moved a step (the same picture, far less work). Off works them all out again every frame."),
    info("tree_thin_pixels", 0.0, 64.0, "px", Scope::Quality, "Trees smaller than this on screen are thinned out and the rest enlarged. 0 = off."),
    info("tree_thin_min_keep", 0.01, 1.0, "", Scope::Quality, "Smallest fraction of far trees that is kept."),
    info("entity_min_pixels", 0.0, 32.0, "px", Scope::Quality, "Entities smaller than this on screen are not drawn; just above it they dissolve out. 0 = draw all."),
    info("entity_budget", 1024.0, 1_048_576.0, "", Scope::Quality, "Most entity instances drawn per frame; past it the largest on screen are kept."),
    info("entity_shadow_pixels", 0.0, 64.0, "px", Scope::Quality, "Entities smaller than this on screen cast no shadow (casters must also cover shadow_min_texels in their cascade)."),
    info("depth_prepass_lods", 0.0, 4.0, "", Scope::Quality, "Depth pre-pass for this many of the nearest vegetation LODs. 0 = off."),
    info("render_scale", 0.25, 2.0, "x", Scope::Quality, "Internal resolution as a fraction of the window: below 1 is faster, above 1 supersamples. Names work too: native 1, ultra_quality 0.77, quality 0.67, balanced 0.58, performance 0.5, ultra_performance 0.33. Below 1 the upscaler (taau by default) rebuilds the window's resolution over several frames."),
    info("cloth", 0.0, 1.0, "", Scope::Quality, "Simulate characters' cloth (skirts, coat tails, dresses, hems) and long hair near the camera: particles on a proxy of each garment, pinned where it is sewn or tied, with gravity, wind and the body's capsules (cloth_state, set_cloth). Off: clothes and hair follow the skin."),
    info("cloth_budget", 0.0, 1_000_000.0, "particles", Scope::Quality, "Most cloth and hair particles simulated per frame, nearest characters first (a dressed person with long hair has a few hundred to two thousand)."),
    info("cloth_distance", 0.0, 200.0, "m", Scope::Quality, "Characters within this distance simulate their cloth and hair (full detail within 60 % of it, fewer substeps beyond); it fades to plain skinning over the next quarter."),
    info("animated_vertex_budget", 0.0, 50_000_000.0, "vertices", Scope::Quality, "Most vertices all animated glTF entities may have together; entities past it stand still in their rest pose. Each costs 32 bytes on the GPU and 32 in memory per vertex (about 144 MB each for the default 4.5 million), plus 64 bytes per bone."),
    info("character_life", 0.0, 1.0, "", Scope::Quality, "People made by the Character Studio live while they are near the camera: they blink, look at whoever they talk with, at the way they walk and at the player, breathe, sway a little, have a mood of their own, and move the mouth, brows and head when they talk or listen. What is set by hand (set_morph_weights, IK targets, interactions) wins."),
    info("character_life_distance", 0.0, 200.0, "m", Scope::Quality, "How far from the camera character_life goes: expressions, speech and breath fade out from two fifths to half of this distance, blinks and looks go on to all of it."),
    info("gpu_skinning", 0.0, 1.0, "", Scope::Quality, "Skin animated glTF entities with a compute shader: the CPU only works out each pose's bone matrices. Off skins them on the CPU."),
    info("anim_lod_distance", 0.0, 10_000.0, "m", Scope::Quality, "Animated entities in view within this distance (and every one within 20 m) get a new pose every frame; beyond it every 2nd, then 4th (twice as far) and 8th frame (four times as far), and out of view every 16th. 0 = every frame."),
    info("upscaler", 0.0, 0.0, "", Scope::Quality, "How a frame rendered below the window's size reaches it: \"taau\" (default: temporal upscaling, the history is kept at the window's resolution), \"dlss\" (NVIDIA DLSS Super Resolution: RTX GPUs, Vulkan, builds with the dlss feature; elsewhere it falls back to taau) or \"off\" (TAA at the internal size, then a plain stretch)."),
    info("cloud_shadows", 0.0, 1.0, "", Scope::Quality, "The clouds cast shadows that drift over the land with them: on the ground, plants, entities, water and the mist, whose sun shafts then fall through the gaps between clouds. A compute pass marches the clouds towards the sun over 24 km round the camera each frame. Weaker as the sky closes over (an overcast sky already dims the sun everywhere)."),
    info("cloud_shadow_resolution", 64.0, 2048.0, "px", Scope::Quality, "Texels on a side of the cloud shadow map, which covers 24 km round the camera (512: one texel for 47 m). The presets set it (low 256, medium and high 512, ultra and extreme 1024)."),
    info("hdr_output", 0.0, 0.0, "", Scope::Display, "HDR output on an HDR display: \"auto\" (default: on when the window's surface offers an HDR format and the display is in HDR mode, Windows HDR on), \"on\" (whenever the surface offers an HDR format) or \"off\". The picture is tone mapped to hdr_peak_nits instead of to white, with menus and HUD text at hdr_paper_white. Screenshots stay SDR. get_state shows `display.hdr`."),
    info("hdr_peak_nits", 0.0, 10000.0, "nits", Scope::Display, "The brightest the picture gets on an HDR display (the sun, its glints, sunlit cloud): about the display's peak brightness. 0 = what the display reports (Windows), else 1000."),
    info("hdr_paper_white", 0.0, 1000.0, "nits", Scope::Display, "How bright white paper, menus and HUD text are on an HDR display; the rest of the picture keeps its SDR brightness relative to it, with highlights above it up to hdr_peak_nits. 0 = the system's SDR content brightness (Windows), else 200."),
    info("rt_reflections", 0.0, 1.0, "", Scope::Quality, "Ray-traced reflections on glossy surfaces (wet streets and puddles, glass, car paint, metal, polished floors, water) on GPUs that ray trace: one ray a pixel, spread by the surface's roughness and averaged over frames by TAA. What it hits is taken from the last frame's picture where that shows it, else shaded from its kind (the ground, a prop's colour, a plant) in the sun and the light probes' light. Off: puddles and water mirror only what is on screen, as without ray tracing."),
    info("rt_reflection_roughness", 0.0, 1.0, "", Scope::Quality, "Surfaces whose own (dry) roughness is below this trace their reflection (fading in from 0.7 of it); rougher ones reflect the sky alone. Wet streets, paving and roofs trace through their film of water (roughness 0.12) while this is above 0.12; turf, brick and walls get little or none. Lower it below 0.12 to trace only puddles, glass, paint and polished metal."),
    info("rt_reflection_distance", 0.0, 2000.0, "m", Scope::Quality, "How far from the camera surfaces trace their reflection (fading out over the last quarter); beyond, water mirrors what is on screen and the rest the sky. The presets set it (low 60, medium 100, high 150, ultra 250, extreme 400)."),
    info("rt_reflection_plants", 0.0, 1.0, "", Scope::Quality, "Trees and bushes show in ray-traced reflections, their leaf cards cut out by their texture. Off: only the ground, buildings, vehicles and props are traced (plants on screen still show through the screen-space fallback)."),
    info("rt_denoise", 0.0, 1.0, "", Scope::Quality, "Denoise the ray-traced sun shadows: one ray a pixel is accumulated over frames (reprojected, clamped to what the pixel's neighbours see now) and filtered three times along surfaces (depth and normal aware), so penumbrae are smooth instead of grainy. Shadows trail moving things by a frame. Only on GPUs that ray trace."),
    SettingInfo { key: "msaa", min: 1.0, max: 4.0, choices: &[1.0, 4.0], unit: "samples", scope: Scope::Quality, live: false, doc: "Anti-aliasing samples (1 or 4). Takes effect after a restart." },
    info("fov", 10.0, 150.0, "deg", Scope::Display, "Vertical field of view."),
    SettingInfo { key: "vsync", min: 0.0, max: 1.0, choices: &[], unit: "", scope: Scope::Display, live: false, doc: "Sync to the display refresh rate. Takes effect after a restart." },
    info("hud", 0.0, 1.0, "", Scope::Display, "Show the stats HUD."),
    info("hud_scale", 0.7, 1.5, "", Scope::Display, "Size of the game's HUD, prompts and minimap (1 = as designed)."),
    info("subtitle_scale", 0.8, 2.0, "", Scope::Display, "Size of dialogue and subtitles (1 = as designed)."),
    info("rumble", 0.0, 1.0, "", Scope::Display, "Strength of gamepad rumble. 0 turns it off."),
    info("volume", 0.0, 1.0, "", Scope::Display, "Master volume. 0 is silent."),
    info("volume_ambience", 0.0, 1.0, "", Scope::Display, "Volume of the world's ambience: wind, leaves, water, birds and insects."),
    info("volume_effects", 0.0, 1.0, "", Scope::Display, "Volume of sound effects: footsteps, chopping, falling trees, splashes."),
    info("volume_music", 0.0, 1.0, "", Scope::Display, "Volume of music played by games."),
    info("volume_ui", 0.0, 1.0, "", Scope::Display, "Volume of interface sounds (saving, menus)."),
    info("volume_dialogue", 0.0, 1.0, "", Scope::Display, "Volume of dialogue: characters speaking, narration."),
    info("volume_vehicles", 0.0, 1.0, "", Scope::Display, "Volume of vehicle engines."),
    info("headphones", 0.0, 1.0, "", Scope::Display, "Place sounds for headphones: the far ear hears them later and duller, as it does with a head in between. Off is for loudspeakers."),
];

pub const PRESETS: &[&str] = &["low", "medium", "high", "ultra", "extreme"];

/// Physics presets: `realistic` is what the masses give and nothing else; `arcade`
/// keeps the firm jump, drops air drag and makes a day last twenty minutes.
pub const PHYSICS_PRESETS: &[&str] = &["realistic", "arcade"];
pub const WEATHER_PRESETS: &[&str] = &["clear", "fair", "cloudy", "overcast", "drizzle", "rain", "storm", "fog", "snow", "blizzard", "changing", "regional"];

/// Names of the whole seasons, in the order of the `season` setting.
pub const SEASONS: &[&str] = &["spring", "summer", "autumn", "winter"];

/// The season at `utime` seconds of the simulation clock on a planet whose year lasts `year` seconds:
/// 0 spring, 1 summer, 2 autumn, 3 winter, running once round in a year. The clock starts at midsummer
/// (the look the world has without seasons). A body that does not orbit a star has summer for ever.
pub fn season_at(utime: f64, year: f64) -> f32 {
    if year <= 0.0 || !utime.is_finite() {
        return 1.0;
    }
    let s = ((1.0 + 4.0 * (utime / year).rem_euclid(1.0)).rem_euclid(4.0)) as f32;
    if s >= 4.0 { 0.0 } else { s }
}

/// What the season does to grass and to every plant, for the shaders (`Globals::season`): the season
/// itself (0..4), how fresh the spring green is (0..1), how much of the grass has gone to straw (0..1)
/// and the height of the grass against summer.
pub fn season_uniform(season: f32) -> [f32; 4] {
    let s = if season.is_finite() { season.rem_euclid(4.0) } else { 1.0 };
    let ss = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    // spring green comes in over late winter and is gone by midsummer
    let fresh = if s < 1.0 { 1.0 - ss(0.15, 1.0, s) } else { ss(3.55, 4.0, s) };
    // straw: grass dries through autumn, is mostly dead in winter and is overgrown by new blades in spring
    let dry = if s < 1.0 { 0.18 * (1.0 - ss(0.0, 0.7, s)) } else if s <= 3.0 { 0.42 * ss(1.15, 2.1, s) + 0.50 * ss(2.1, 3.0, s) } else { 0.92 - 0.74 * ss(3.4, 4.0, s) };
    // height: full in summer, beaten down by winter, growing again through spring
    let height = if s < 1.0 { 0.72 + 0.28 * ss(0.0, 1.0, s) } else if s <= 3.0 { 1.0 - 0.12 * ss(1.3, 2.2, s) - 0.30 * ss(2.2, 3.0, s) } else { 0.58 + 0.14 * ss(3.4, 4.0, s) };
    [s, fresh, dry, height]
}

/// The season at a place on the home planet, from the `season` setting (which is the northern hemisphere's), the
/// sine of the latitude and the climate's temperature there (`place_temp`). Twin of `season_set` in
/// shaders/common.wgsl (which gets the two hemispheres' `season_uniform` from the engine and does the rest per
/// pixel). Returns:
/// - the place's `season_uniform`: south of the equator half a year on; in warm country the seasons fade out
///   (`temper`: 1 where the climate is temperate or colder, 0 in the tropics, and 0 within a few degrees of the
///   equator, where the hemispheres meet): the season runs back towards summer and the grass stays green and full;
/// - `temper`;
/// - the dry season of the tropics, 0..1: the months when the sun stands over the other hemisphere (none on the
///   equator itself, which has rain all year; fades out with `temper`). Where it bites depends on the climate
///   (`tropical_dry_share`);
/// - winter, 0..1, from late autumn to the end of winter where the seasons are full: where it is cold enough
///   (`winter_snow`) snow lies.
pub fn season_place(season: f32, sin_lat: f32, temp: f32) -> ([f32; 4], f32, f32, f32) {
    let ss = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    let s = if season.is_finite() { season.rem_euclid(4.0) } else { 1.0 };
    let a = sin_lat.abs();
    let temper = (1.0 - ss(0.60, 0.74, temp)) * ss(0.02, 0.08, a);
    let base = season_uniform(if sin_lat < 0.0 { s + 2.0 } else { s });
    let sh = base[0];
    // (towards the tropics the phase is pulled back to midsummer: late winter from the spring side, the rest from
    // the autumn side)
    let d = sh - 1.0;
    let d = if d > 2.0 { d - 4.0 } else { d };
    // (the place's own calendar first, so the grass's freshness and straw keep step with the trees; then the fade
    // towards the tropics)
    let l = season_uniform(1.0 + season_lag(d, temp));
    let dl = if l[0] - 1.0 > 2.0 { l[0] - 5.0 } else { l[0] - 1.0 };
    let x = (1.0 + dl * temper).rem_euclid(4.0);
    let u = [x, l[1] * temper, l[2] * temper, 1.0 + (l[3] - 1.0) * temper];
    let (dryph, winter) = season_hemisphere(sh);
    (u, temper, (1.0 - temper) * dryph * ss(0.05, 0.15, a), temper * winter)
}

/// Cold country is ahead in the autumn and behind in the spring, warm country the other way round: `d` is how far the
/// season is from midsummer (-2..2, negative on the spring side); a place colder than `SEASON_LAG_T` runs faster into the
/// winter (by up to almost half a season) and comes out of it later, and all places meet at midwinter and midsummer. Twin of
/// `season_lag` in shaders/common.wgsl.
pub fn season_lag(d: f32, temp: f32) -> f32 {
    let (a, k) = (d.abs().min(2.0), ((SEASON_LAG_T - temp) * 3.0).clamp(-0.6, 0.9));
    d.signum() * (a + 0.5 * k * a * (2.0 - a))
}
pub const SEASON_LAG_T: f32 = 0.45;

/// What a hemisphere's season (`season_uniform(..)[0]`) means for the tropics and for snow: (how far into the dry
/// season the tropics are, 0 at the height of the rains .. 1 at the height of the dry season; how much winter it
/// is, 0..1, from late autumn to the end of winter). The same for every place in the hemisphere, so the engine
/// works them out for the shaders (`Globals::season_x`).
pub fn season_hemisphere(sh: f32) -> (f32, f32) {
    let ss = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    (0.5 - 0.5 * (sh * std::f32::consts::FRAC_PI_2).sin(), ss(2.4, 2.9, sh) * (1.0 - ss(3.6, 3.95, sh)))
}

/// The temperature `season_place` reads: the climate's (`ClimatePoint::temp`, 0 polar .. 1 equatorial, colder
/// with height), or on a planet without climates (one biome everywhere) a temperate one, colder towards the poles.
pub fn place_temp(climate_temp: Option<f32>, sin_lat: f32) -> f32 {
    climate_temp.unwrap_or(0.6 - 0.5 * sin_lat.abs())
}

/// How much the tropical dry season browns a place of this moisture (0 arid .. 1 drenched): the savanna and
/// the dry woods between the deserts, which are dry all year, and the rain forest, which never is.
pub fn tropical_dry_share(moist: f32) -> f32 {
    let ss = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    ss(0.14, 0.26, moist) * (1.0 - ss(0.52, 0.70, moist))
}

/// Snow lying in winter at a place of this climate temperature (0 polar .. 1 equatorial, colder with height) and
/// moisture (0 arid .. 1 drenched). Twin of `winter_snow` in shaders/common.wgsl.
pub fn winter_snow(winter: f32, temp: f32, moist: f32) -> f32 {
    let ss = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    // Snow lies where the place is cold (the boreal and polar country, high ground). The cool temperate woods get
    // at most a light dusting in the depth of winter, and warm or dry country none: the deserts and canyonlands in
    // the southern winter of the default date came out white (and from orbit the whole south looked snowbound).
    winter * (1.0 - ss(0.30, 0.45, temp)).max(0.12 * (1.0 - ss(0.45, 0.56, temp)) * ss(0.10, 0.25, moist))
}

/// The weather at a moment of the simulation clock (in days of the home planet): cloud cover, rain,
/// fog density and wind. One slow curve, the "state of the sky", wanders between settled and stormy
/// over many hours: fair spells are the most common, cloud builds before rain and wind rises with it,
/// and now and then a calm, clear night ends in morning fog. The same clock gives the same weather.
pub fn weather_at(days: f64, seed: u32) -> (f32, f32, f32, f32) {
    use crate::noise;
    let d = days.rem_euclid(4096.0) as f32;
    let n = |f: f32, o: u32, s: u32| noise::fbm(glam::Vec2::new(d * f, 0.37 + s as f32), o, seed ^ s);
    let w = (0.46 + 0.30 * n(1.3, 2, 0x51)).clamp(0.0, 1.0);
    let cover = 0.06 + 0.94 * noise::smoothstep(0.28, 0.70, w);
    let rain = noise::smoothstep(0.70, 0.92, w);
    let wind = (0.55 + 2.7 * noise::smoothstep(0.50, 0.97, w) + 0.18 * n(5.0, 2, 0x52)).clamp(0.2, 4.0);
    // fog: in settled, still air around dawn
    let hour = d.fract() * 24.0;
    let dawn = noise::smoothstep(3.0, 5.5, hour) * (1.0 - noise::smoothstep(7.0, 10.0, hour));
    let foggy = dawn * (1.0 - noise::smoothstep(0.25, 0.40, w)) * noise::smoothstep(0.1, 0.4, n(0.9, 1, 0x53));
    let fog = 0.00004 + 0.00035 * rain + 0.006 * foggy;
    // (it lies under a clear or broken sky: the night's clear air is what cooled the ground)
    (cover.max(0.45 * foggy), rain, fog, wind)
}
/// Camera rigs for the `view` setting.
pub const VIEWS: &[&str] = &["first", "third", "iso", "top", "side"];

/// The view name for what a person may type: "1p" is "first", "3p" is "third".
pub fn view_alias(name: &str) -> &str {
    match name {
        "1p" | "fp" | "firstperson" | "first_person" => "first",
        "3p" | "tp" | "thirdperson" | "third_person" => "third",
        n => n,
    }
}

/// Art styles, in the order of the id the shaders see (`G.style.x`).
/// Ways to bring a frame rendered at `render_scale` up to the window (`Settings::upscaler`).
pub const UPSCALERS: &[&str] = &["taau", "dlss", "off"];

/// Choices of `Settings::hdr_output`.
pub const HDR_OUTPUTS: &[&str] = &["auto", "on", "off"];

/// Named render scales (`set_settings {"render_scale": "balanced"}`), the usual upscaler quality modes.
pub const RENDER_SCALE_PRESETS: &[(&str, f32)] = &[("native", 1.0), ("ultra_quality", 0.77), ("quality", 0.67), ("balanced", 0.58), ("performance", 0.5), ("ultra_performance", 0.33)];

pub const STYLES: &[&str] = &["photoreal", "toon", "lowpoly", "pixel", "sketch", "painterly"];
/// Shader id of a style name (0 = photoreal, also for unknown names).
pub fn style_id(name: &str) -> u32 {
    STYLES.iter().position(|s| *s == name).unwrap_or(0) as u32
}

pub fn setting_info(key: &str) -> Option<&'static SettingInfo> {
    SETTING_INFO.iter().find(|i| i.key == key)
}

/// Names closest to `key`, for "did you mean" messages.
pub fn suggest<'a>(key: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    fn dist(a: &str, b: &str) -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut cur = vec![i; b.len() + 1];
            for j in 1..=b.len() {
                cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + (a[i - 1] != b[j - 1]) as usize);
            }
            prev = cur;
        }
        prev[b.len()]
    }
    let key = key.to_lowercase();
    candidates
        .map(|c| (if c.contains(&key) || key.contains(c) { 1 } else { dist(&key, c) }, c))
        .filter(|(d, c)| *d <= (c.len() / 3).max(2))
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

fn check_range(key: &str, v: &serde_json::Value) -> Result<(), String> {
    let Some(i) = setting_info(key) else { return Ok(()) };
    let Some(x) = v.as_f64() else { return Ok(()) };
    if !x.is_finite() {
        return Err(format!("{key} must be a finite number"));
    }
    if !i.choices.is_empty() {
        if !i.choices.contains(&x) {
            return Err(format!("{key} must be one of {:?} (got {x})", i.choices));
        }
    } else if x < i.min || x > i.max {
        return Err(format!("{key} must be between {} and {} {} (got {x})", i.min, i.max, i.unit).replace("  ", " "));
    }
    Ok(())
}

impl Settings {
    /// Like `set_field`, with range checks and friendlier errors. `time_of_day` wraps.
    pub fn set_checked(&mut self, key: &str, mut value: serde_json::Value) -> Result<(), String> {
        if key == "weather" {
            return self.set_field(key, value);
        }
        let obj = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let Some(cur) = obj.get(key) else {
            let keys: Vec<String> = obj.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
            let hint = suggest(key, keys.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("unknown setting '{key}'{hint}. Call describe_settings for the list."));
        };
        // render_scale by name: "quality", "performance", ...
        if key == "render_scale"
            && let Some(name) = value.as_str()
            && let Some(&(_, x)) = RENDER_SCALE_PRESETS.iter().find(|(n, _)| *n == name) {
                value = serde_json::json!(x);
            }
        // accept "true"/"12" strings from the console and --set
        if let (Some(s), false) = (value.as_str(), cur.is_string()) {
            value = serde_json::from_str(s).map_err(|_| format!("{key} expects a {}, got \"{s}\"", if cur.is_boolean() { "boolean (true/false)" } else { "number" }))?;
        }
        if cur.is_boolean() && !value.is_boolean() {
            match value.as_f64() {
                Some(x) if x == 0.0 || x == 1.0 => value = serde_json::Value::Bool(x == 1.0),
                _ => return Err(format!("{key} expects true or false")),
            }
        }
        if cur.is_number() && !value.is_number() {
            return Err(format!("{key} expects a number"));
        }
        if key == "time_of_day"
            && let Some(x) = value.as_f64().filter(|x| x.is_finite()) {
                value = serde_json::json!(x.rem_euclid(24.0));
            }
        if key == "season"
            && let Some(x) = value.as_f64().filter(|x| x.is_finite()) {
                value = serde_json::json!(x.rem_euclid(4.0));
            }
        check_range(key, &value)?;
        self.set_field(key, value)?;
        // (weather set by hand wins over the weather of the place)
        if matches!(key, "cloud_cover" | "rain" | "snow") {
            self.weather_regional = false;
        }
        Ok(())
    }

    /// Clamp every out-of-range value (after loading a file). Returns what was changed.
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = vec![];
        let Ok(mut obj) = serde_json::to_value(&*self) else { return notes };
        let def = serde_json::to_value(Settings::default()).unwrap_or_default();
        let Some(map) = obj.as_object_mut() else { return notes };
        for i in SETTING_INFO {
            let Some(v) = map.get(i.key).and_then(|v| v.as_f64()) else { continue };
            let fixed = if !v.is_finite() {
                def[i.key].as_f64().unwrap_or(i.min)
            } else if i.key == "time_of_day" {
                v.rem_euclid(24.0)
            } else if i.key == "season" {
                v.rem_euclid(4.0)
            } else if !i.choices.is_empty() {
                // nearest allowed value
                i.choices.iter().copied().fold(i.choices[0], |a, c| if (c - v).abs() < (a - v).abs() { c } else { a })
            } else {
                v.clamp(i.min, i.max)
            };
            if fixed != v {
                notes.push(format!("{} {} is out of range, using {}", i.key, v, fixed));
                let was_int = def[i.key].is_u64() || def[i.key].is_i64();
                map.insert(i.key.to_string(), if was_int { serde_json::json!(fixed as u64) } else { serde_json::json!(fixed) });
            }
        }
        if !notes.is_empty()
            && let Ok(s) = serde_json::from_value(obj) {
                *self = s;
            }
        notes
    }

    /// Parse settings from JSON without failing on a bad field: unknown keys and bad
    /// values are skipped and reported, everything else is applied on top of `self`.
    pub fn merge_lenient(&mut self, v: &serde_json::Value, only: Option<&[Scope]>) -> Vec<String> {
        let mut notes = vec![];
        let Some(map) = v.as_object() else {
            notes.push("settings must be a JSON object".to_string());
            return notes;
        };
        for (k, val) in map {
            if let Some(scopes) = only {
                match setting_info(k) {
                    Some(i) if scopes.contains(&i.scope) => {}
                    _ => continue,
                }
            }
            let mut t = self.clone();
            match t.set_field(k, val.clone()) {
                Ok(()) => *self = t,
                Err(e) => notes.push(e),
            }
        }
        notes.extend(self.sanitize());
        notes
    }

    /// The subset of settings that belongs in the user's settings file.
    pub fn user_subset(&self) -> serde_json::Value {
        let all = serde_json::to_value(self).unwrap_or_default();
        let mut out = serde_json::Map::new();
        for i in SETTING_INFO.iter().filter(|i| i.scope != Scope::World) {
            if let Some(v) = all.get(i.key) {
                out.insert(i.key.to_string(), v.clone());
            }
        }
        serde_json::Value::Object(out)
    }

    /// Name of the preset the quality settings currently match, if any.
    pub fn preset_name(&self) -> Option<&'static str> {
        PRESETS.iter().copied().find(|p| {
            let mut t = self.clone();
            t.apply_preset(p);
            serde_json::to_value(&t).ok() == serde_json::to_value(self).ok()
        })
    }

    /// Every setting with its value, default, range, unit, scope and doc, plus the presets.
    pub fn describe(&self) -> serde_json::Value {
        use serde_json::json;
        let cur = serde_json::to_value(self).unwrap_or_default();
        let def = serde_json::to_value(Settings::default()).unwrap_or_default();
        let mut list = vec![];
        if let Some(map) = def.as_object() {
            // table order first, then anything the table does not know yet
            let mut keys: Vec<&str> = SETTING_INFO.iter().map(|i| i.key).filter(|k| map.contains_key(*k)).collect();
            for k in map.keys() {
                if !keys.contains(&k.as_str()) {
                    keys.push(k);
                }
            }
            for k in keys {
                let d = &def[k];
                let ty = if d.is_boolean() { "boolean" } else if d.is_u64() || d.is_i64() { "integer" } else if d.is_number() { "number" } else { "string" };
                let mut e = json!({"key": k, "type": ty, "value": cur[k], "default": d});
                match setting_info(k) {
                    Some(i) => {
                        if ty != "boolean" {
                            if i.choices.is_empty() {
                                e["min"] = json!(i.min);
                                e["max"] = json!(i.max);
                            } else {
                                e["choices"] = json!(i.choices);
                            }
                        }
                        e["unit"] = json!(i.unit);
                        e["scope"] = json!(i.scope.name());
                        e["live"] = json!(i.live);
                        e["doc"] = json!(i.doc);
                    }
                    None => e["doc"] = json!("(undocumented)"),
                }
                list.push(e);
            }
        }
        let mut presets = serde_json::Map::new();
        for p in PRESETS {
            let mut t = Settings::default();
            t.apply_preset(p);
            let tv = serde_json::to_value(&t).unwrap_or_default();
            let mut diff = serde_json::Map::new();
            for i in SETTING_INFO.iter().filter(|i| i.scope == Scope::Quality) {
                if let Some(v) = tv.get(i.key) {
                    diff.insert(i.key.to_string(), v.clone());
                }
            }
            presets.insert(p.to_string(), serde_json::Value::Object(diff));
        }
        json!({
            "settings": list,
            "presets": presets,
            "current_preset": self.preset_name(),
            "scopes": {"world": "saved with scenes", "quality": "set by presets; kept in the user settings file", "display": "kept in the user settings file"},
        })
    }
}

// ---------------------------------------------------------------- user config file

/// What `autbot_settings.json` holds: the player's quality/display choices and window.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UserConfig {
    /// Quality and display settings only (see `Scope`).
    pub settings: serde_json::Value,
    pub window_width: u32,
    pub window_height: u32,
    pub fullscreen: bool,
    pub show_help_on_start: bool,
    /// Key, mouse and gamepad bindings and look options (see input.rs).
    #[serde(default)]
    pub input: crate::input::InputConfig,
}

impl Default for UserConfig {
    fn default() -> Self {
        UserConfig { settings: serde_json::json!({}), window_width: 0, window_height: 0, fullscreen: false, show_help_on_start: true, input: Default::default() }
    }
}

impl UserConfig {
    /// Read the file. A missing file is fine; a broken one is reported and ignored.
    /// The old format (a flat settings object) is still accepted.
    pub fn load(path: &str) -> (UserConfig, Vec<String>) {
        let mut notes = vec![];
        let Ok(text) = std::fs::read_to_string(path) else { return (UserConfig::default(), notes) };
        let v: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                notes.push(format!("{path}: not valid JSON ({e}); using defaults"));
                return (UserConfig::default(), notes);
            }
        };
        if v.get("settings").is_some_and(|s| s.is_object()) {
            match serde_json::from_value::<UserConfig>(v) {
                Ok(c) => (c, notes),
                Err(e) => {
                    notes.push(format!("{path}: {e}; using defaults"));
                    (UserConfig::default(), notes)
                }
            }
        } else if v.is_object() {
            (UserConfig { settings: v, ..Default::default() }, notes)
        } else {
            notes.push(format!("{path}: expected a JSON object; using defaults"));
            (UserConfig::default(), notes)
        }
    }

    /// Write atomically (temp file, then rename) so a crash cannot leave half a file.
    pub fn save(&self, path: &str) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::robust::write_atomic(std::path::Path::new(path), text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_are_in_range() {
        let mut s = Settings::default();
        assert!(s.sanitize().is_empty(), "defaults must pass their own range checks");
        for p in PRESETS {
            let mut s = Settings::default();
            assert!(s.apply_preset(p));
            assert_eq!(s.sanitize(), Vec::<String>::new(), "preset {p}");
            assert_eq!(s.preset_name(), Some(*p));
        }
        assert!(!Settings::default().apply_preset("nope"));
    }

    #[test]
    fn every_table_row_names_a_real_field() {
        let def = serde_json::to_value(Settings::default()).unwrap();
        for i in SETTING_INFO {
            assert!(def.get(i.key).is_some(), "SETTING_INFO row '{}' has no field", i.key);
            assert!(!i.doc.is_empty());
        }
    }

    #[test]
    fn set_checked_validates() {
        let mut s = Settings::default();
        s.set_checked("tree_distance", json!(5000)).unwrap();
        assert_eq!(s.tree_distance, 5000.0);
        assert!(s.set_checked("tree_distance", json!(1e9)).unwrap_err().contains("between"));
        assert!(s.set_checked("tree_distance", json!("far")).is_err());
        assert!(s.set_checked("msaa", json!(3)).unwrap_err().contains("one of"));
        s.set_checked("msaa", json!(1)).unwrap();
        s.set_checked("vsync", json!("true")).unwrap();
        assert!(s.vsync);
        s.set_checked("hud", json!(0)).unwrap();
        assert!(!s.hud);
        s.set_checked("fov", json!("90")).unwrap();
        assert_eq!(s.fov, 90.0);
        s.set_checked("time_of_day", json!(25.5)).unwrap();
        assert!((s.time_of_day - 1.5).abs() < 1e-4);
        let e = s.set_checked("tree_distanse", json!(1)).unwrap_err();
        assert!(e.contains("did you mean 'tree_distance'"), "{e}");
        assert_eq!(s.tree_distance, 5000.0, "a failed set must not change anything");
    }

    #[test]
    fn sanitize_clamps_bad_files() {
        let mut s = Settings::default();
        let notes = s.merge_lenient(&json!({"tree_distance": 1e12, "msaa": 3, "fov": -5, "bogus": 1, "hud": "yes", "time_of_day": 30.0}), None);
        assert_eq!(s.tree_distance, 20_000.0);
        assert_eq!(s.msaa, 4);
        assert_eq!(s.fov, 10.0);
        assert!((s.time_of_day - 6.0).abs() < 1e-4);
        assert!(s.hud, "bad value skipped, default kept");
        assert!(notes.iter().any(|n| n.contains("bogus")));
    }

    #[test]
    fn merge_respects_scope() {
        let mut s = Settings::default();
        s.merge_lenient(&json!({"seed": 5, "fov": 90.0, "tree_distance": 1000.0}), Some(&[Scope::Quality, Scope::Display]));
        assert_eq!(s.seed, 1337, "world settings are not taken from the user file");
        assert_eq!(s.fov, 90.0);
        assert_eq!(s.tree_distance, 1000.0);
        let u = s.user_subset();
        assert!(u.get("seed").is_none() && u.get("fov").is_some());
    }

    #[test]
    fn json_round_trip_and_partial_files() {
        let mut s = Settings::default();
        s.apply_preset("ultra");
        s.seed = 42;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&s).unwrap());
        let partial: Settings = serde_json::from_str(r#"{"seed": 7}"#).unwrap();
        assert_eq!(partial.seed, 7);
        assert_eq!(partial.tree_distance, Settings::default().tree_distance);
    }

    #[test]
    fn describe_lists_everything() {
        let d = Settings::default().describe();
        let n = serde_json::to_value(Settings::default()).unwrap().as_object().unwrap().len();
        assert_eq!(d["settings"].as_array().unwrap().len(), n);
        assert_eq!(d["current_preset"], "high");
        assert_eq!(d["presets"]["ultra"]["tree_distance"], 10000.0);
    }

    #[test]
    fn user_config_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("autbot_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.json");
        let p = p.to_str().unwrap();
        let c = UserConfig { settings: json!({"fov": 80.0}), window_width: 1920, window_height: 1080, fullscreen: true, show_help_on_start: false, ..Default::default() };
        c.save(p).unwrap();
        assert_eq!(UserConfig::load(p).0, c);
        // old flat format
        std::fs::write(p, r#"{"fov": 100.0, "seed": 3}"#).unwrap();
        let (c, notes) = UserConfig::load(p);
        assert!(notes.is_empty());
        assert_eq!(c.settings["fov"], 100.0);
        // broken file
        std::fs::write(p, "{nope").unwrap();
        let (c, notes) = UserConfig::load(p);
        assert_eq!(c, UserConfig::default());
        assert_eq!(notes.len(), 1);
        assert_eq!(UserConfig::load("does/not/exist.json").0, UserConfig::default());
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod weather_tests {
    use super::*;

    #[test]
    fn changing_weather_stays_in_range_and_is_mostly_dry() {
        let (mut wet, mut clear, mut storm, n) = (0, 0, 0, 24 * 400);
        let mut prev = weather_at(0.0, 7).0;
        for i in 0..n {
            let (cover, rain, fog, wind) = weather_at(i as f64 / 24.0, 7);
            assert!((0.0..=1.0).contains(&cover) && (0.0..=1.0).contains(&rain), "{cover} {rain}");
            assert!((0.0..=0.01).contains(&fog) && (0.0..=10.0).contains(&wind), "{fog} {wind}");
            assert!((cover - prev).abs() < 0.65, "cover jumps within an hour: {prev} -> {cover}");
            prev = cover;
            wet += (rain > 0.05) as i32;
            clear += (cover < 0.45) as i32;
            storm += (rain > 0.8) as i32;
        }
        let f = |c: i32| c as f32 / n as f32;
        assert!(f(wet) > 0.04 && f(wet) < 0.35, "share of wet hours {}", f(wet));
        assert!(f(clear) > 0.3, "share of fair hours {}", f(clear));
        assert!(f(storm) > 0.002, "storms never come: {}", f(storm));
    }

    #[test]
    fn lightning_only_in_storms_and_in_short_flashes() {
        use crate::engine::Engine;
        let (mut lit, n) = (0, 60_000);
        for i in 0..n {
            let t = i as f64 * 0.01;
            assert_eq!(Engine::lightning(t, 0.5, 1.0).0, 0.0, "no lightning in ordinary rain");
            assert_eq!(Engine::lightning(t, 1.0, 0.0).0, 0.0, "lightning 0 turns it off");
            let (f, az) = Engine::lightning(t, 1.0, 1.0);
            assert!((0.0..=1.0).contains(&f) && (0.0..=std::f32::consts::TAU).contains(&az));
            lit += (f > 0.2) as i32;
        }
        let share = lit as f32 / n as f32;
        assert!(share > 0.003 && share < 0.08, "share of the time the sky is lit: {share}");
        assert_eq!(Engine::lightning(3.0, 0.0, 2.0).0, 1.0, "2 holds the flash");
    }

    #[test]
    fn weather_set_by_hand_wins_over_the_place() {
        let mut s = Settings::default();
        assert!(s.weather_regional, "every place has its own weather by default");
        s.set_checked("cloud_cover", serde_json::json!(0.8)).unwrap();
        assert!(!s.weather_regional && s.cloud_cover == 0.8);
        assert!(s.apply_weather_preset("regional") && s.weather_regional && !s.weather_auto);
        assert!(s.apply_weather_preset("storm") && !s.weather_regional);
        s.weather_regional = true;
        assert!(s.apply_weather_preset("changing") && !s.weather_regional && s.weather_auto);
        // (a scene's settings are not "by hand": the place still rules)
        let mut s = Settings::default();
        s.merge_lenient(&serde_json::json!({"cloud_cover": 0.25}), None);
        assert!(s.weather_regional);
    }

    #[test]
    fn weather_presets_switch_changing_weather() {
        let mut s = Settings::default();
        assert!(s.apply_weather_preset("changing") && s.weather_auto);
        s.apply_weather_clock(3.3, 7);
        assert!(s.apply_weather_preset("clear") && !s.weather_auto && s.cloud_cover < 0.1);
    }

    #[test]
    fn seasons_by_hemisphere_and_none_in_the_tropics() {
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-5);
        for i in 0..80 {
            let s = i as f32 * 0.05;
            // the north has the setting's season, the south the one half a year on
            let (n, tn, _, _) = season_place(s, 0.8, SEASON_LAG_T);
            let (so, ts, _, _) = season_place(s, -0.8, SEASON_LAG_T);
            assert!(tn == 1.0 && ts == 1.0 && near(n, season_uniform(s)) && near(so, season_uniform(s + 2.0)), "{s}");
            // in the tropics it is always midsummer, and on the equator there is no dry season (rain all year)
            let (e, te, de, we) = season_place(s, 0.0, 0.8);
            assert!(te == 0.0 && de == 0.0 && we == 0.0 && near(e, [1.0, 0.0, 0.0, 1.0]), "{s}: {e:?}");
            assert!(near(season_place(s, 0.4, 0.8).0, [1.0, 0.0, 0.0, 1.0]));
            // and the two hemispheres meet without a step, even in cold highlands on the equator
            let (a, _, da, _) = season_place(s, 0.01, 0.3);
            let (b, _, db, _) = season_place(s, -0.01, 0.3);
            assert!(near(a, b) && (da - db).abs() < 1e-6);
        }
        // the dry season of the tropics comes in the local winter, the rains in summer
        let (_, _, dry_n, _) = season_place(3.0, 0.3, 0.8);
        let (_, _, dry_s, _) = season_place(3.0, -0.3, 0.8);
        assert!(dry_n > 0.3 && dry_s < 0.01, "{dry_n} {dry_s}");
        // winter snow at the height of winter where it is cold, none in the summer or in warm country
        let (_, _, _, w) = season_place(3.0, 0.8, 0.3);
        assert!(winter_snow(w, 0.3, 0.5) > 0.9 && winter_snow(w, 0.7, 0.5) == 0.0 && season_place(1.0, 0.8, 0.3).3 == 0.0);
        // a temperate wood gets a dusting at most, a cool desert or the canyonlands none
        assert!(winter_snow(w, 0.50, 0.63) < 0.1 && winter_snow(w, 0.50, 0.63) > 0.0);
        assert!(winter_snow(w, 0.545, 0.0) == 0.0 && winter_snow(w, 0.62, 0.22) == 0.0);
        // the spawn of the default world (temperate forest a few degrees north of the equator) has full seasons
        assert!(season_place(3.0, 0.12, 0.59).1 == 1.0);
        // a cold valley is further into the autumn and still in winter when a warm lowland has its spring; both
        // have their midsummer and midwinter together
        let x = |s: f32, t: f32| season_place(s, 0.8, t).0[0];
        assert!(x(1.8, 0.25) > x(1.8, 0.45) + 0.1 && x(1.8, 0.58) < x(1.8, 0.45) - 0.05 && x(1.8, 0.25) < 2.2);
        assert!(x(0.4, 0.25) < x(0.4, 0.45) - 0.1 && x(0.4, 0.58) > x(0.4, 0.45));
        // and its grass with it: more straw in the cold valley's autumn, fresher in the warm lowland's spring
        let g = |s: f32, t: f32| season_place(s, 0.8, t).0;
        assert!(g(1.8, 0.25)[2] > g(1.8, 0.45)[2] + 0.02 && g(0.4, 0.58)[1] < g(0.4, 0.45)[1] && g(0.4, 0.25)[1] > g(0.4, 0.45)[1]);
        for t in [0.2, 0.45, 0.58] { assert!((x(1.0, t) - 1.0).abs() < 1e-6 && (x(3.0, t) - 3.0).abs() < 1e-6, "{t}"); }
        // a planet without climates is temperate, colder towards the poles
        assert!(place_temp(None, 0.12) < 0.6 && place_temp(None, 0.9) < 0.2 && place_temp(Some(0.7), 0.9) == 0.7);
        assert!(tropical_dry_share(0.4) == 1.0 && tropical_dry_share(0.05) == 0.0 && tropical_dry_share(0.9) == 0.0);
    }

    #[test]
    fn seasons_wrap_follow_the_orbit_and_leave_summer_alone() {
        let mut s = Settings::default();
        assert_eq!(s.season, 1.0);
        assert!(!s.season_auto);
        // summer is exactly the look without seasons: nothing fresh, nothing dry, full height
        assert_eq!(season_uniform(1.0), [1.0, 0.0, 0.0, 1.0]);
        // every value stays in range and nothing jumps as the year goes round (4 = 0)
        let mut prev = season_uniform(0.0);
        for i in 1..=4000 {
            let u = season_uniform(i as f32 * 0.001);
            assert!((0.0..4.0).contains(&u[0]) && (0.0..=1.0).contains(&u[1]) && (0.0..=1.0).contains(&u[2]) && (0.5..=1.0).contains(&u[3]), "{u:?}");
            for k in 1..4 {
                assert!((u[k] - prev[k]).abs() < 0.01, "season {} jumps: {prev:?} -> {u:?}", i as f32 * 0.001);
            }
            prev = u;
        }
        assert!(season_uniform(3.0)[2] > 0.8 && season_uniform(3.0)[3] < 0.7, "winter grass is straw and short");
        assert!(season_uniform(0.0)[1] > 0.99 && season_uniform(2.0)[1] == 0.0);
        // the orbit: midsummer on day 0, autumn a quarter of a year on, back to summer after a year
        let year = 365.0 * 86_400.0;
        assert_eq!(season_at(0.0, year), 1.0);
        assert!((season_at(0.25 * year, year) - 2.0).abs() < 1e-4);
        assert!((season_at(0.75 * year, year) - 0.0).abs() < 1e-4);
        assert!((season_at(-0.25 * year, year) - 0.0).abs() < 1e-4);
        assert!((season_at(7.5 * year, year) - 3.0).abs() < 1e-3);
        assert_eq!(season_at(123.0, 0.0), 1.0, "no orbit, no seasons");
        // off: the clock leaves the season alone; on: it sets it, and never touches the snow
        s.apply_season_clock(0.5 * year, year);
        assert_eq!(s.season, 1.0);
        s.snow_cover = 0.4;
        assert!(s.apply_season("auto") && s.season_auto);
        s.apply_season_clock(0.5 * year, year);
        assert!((s.season - 3.0).abs() < 1e-4 && s.snow_cover == 0.4 && s.snow == 0.0);
        // naming a season or a number turns auto off; numbers wrap
        assert!(s.apply_season("autumn") && !s.season_auto && s.season == 2.0);
        assert!(s.apply_season("5.5") && (s.season - 1.5).abs() < 1e-6);
        assert!(!s.apply_season("monsoon"));
        s.set_checked("season", serde_json::json!(6.0)).unwrap();
        assert_eq!(s.season, 2.0);
        s.set_checked("season_auto", serde_json::json!(true)).unwrap();
        assert!(s.season_auto);
    }
}
