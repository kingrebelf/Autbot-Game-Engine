# Settings

Every setting of the engine, the quality presets, and the ways to change them. The list on this page was taken
from `describe_settings` on this build; that tool is always the authority for the engine you are running.

## Contents

- [Changing settings](#changing-settings)
- [Quality presets](#quality-presets)
- [World settings](#world-settings)
- [Quality settings](#quality-settings)
- [Display settings](#display-settings)
- [What is saved, and what wins at start-up](#what-is-saved-and-what-wins-at-start-up)

## Changing settings

| Where | How |
| --- | --- |
| In the game menu | `Esc`: quality, resolution, fullscreen, time of day, field of view, VSync, stats HUD |
| In the console | `set tree_distance 3000`, `get tree_distance`, `settings` (lists all), `preset ultra`, `time 18.5` |
| On the command line | `autbot.exe --preset ultra --set tree_distance=8000 --set fov=80 --time 18.5` |
| From an agent or script | `set_settings {"tree_distance": 3000, "time_of_day": 18.5}`, `get_settings`, `describe_settings` |
| In a scene file | the `settings` object, see [SCENES.md](SCENES.md) |

Values are checked against the ranges below. `set_settings` changes nothing if any value in the call is out of
range or misspelled, and tells you which.

All settings take effect at once, except `msaa` and `vsync`, which need a restart.

## Quality presets

A preset sets the quality settings as a group. It does not touch world or display settings.

| | low | medium | high | ultra | extreme |
| --- | --- | --- | --- | --- | --- |
| `tree_distance` | 1,500 m | 3,000 m | 5,000 m | 10,000 m | 16,000 m |
| `ground_distance` | 110 m | 160 m | 220 m | 320 m | 400 m |
| `grass_distance` | 25 m | 40 m | 55 m | 80 m | 100 m |
| `lod0` / `lod1` / `lod2` | 25 / 90 / 300 m | 35 / 130 / 450 m | 45 / 170 / 600 m | 70 / 260 / 1,000 m | 90 / 340 / 1,300 m |
| `shadow_resolution` | 1024 | 2048 | 2048 | 4096 | 4096 |
| `shadow_distance` | 300 m | 500 m | 700 m | 1,000 m | 1,400 m |
| `msaa` | 1 | 4 | 4 | 4 | 4 |
| `tree_thin_pixels` | 5 | 4 | 4 | 5 | 5 |

The other quality settings (ambient occlusion, bounce light, sky occlusion, TAA, shadow scheduling, occlusion
culling, `render_scale`) have the same value in every preset: their defaults.

Ways to choose one: the `Esc` menu, the console (`preset high`), the command line (`--preset high`), or
`set_settings {"preset": "high"}`.

- `--preset auto` picks `high` on a dedicated graphics card, `medium` on integrated graphics and `low`
  otherwise. `Play Autbot.bat` uses it on the first start.
- `set_settings {"preset": "extreme"}` is refused in this build although the preset exists; use the console
  command instead: `command {"line": "preset extreme"}`.
- `ultra` and `extreme` need a strong graphics card with plenty of memory, and should only be used on the home
  planet: see [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).

Frame times per preset are in [PERFORMANCE.md](PERFORMANCE.md).

## World settings

These describe the world. They are saved in scenes.

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| `seed` | 1337 | 0 to 4,294,967,295 | World seed. Changing it generates a different world. |
| `planet_radius` | 320000 m | 2,000 to 100,000,000 | Radius of the home planet of the default star system. Changing it rebuilds the universe. |
| `world_size` | 80000 m | 1,000 to 250,000 | Size of the flat world of old scenes. Only used to re-base their heights when they are loaded onto the planet. |
| `world_year` | 2025 | -10,000 to 3,000 | Calendar year of the world (negative = BCE). Planning tools build for it when a call names no period of its own. |
| `technology` | -1 | -1 to 10 | Technology level: 0 stone age, 5 railways, 6 airfields, 7.3 container ports, 10 spaceflight. -1 follows `world_year`. |
| `water_level` | 40 m | -1,000 to 5,000 | Sea level of the home planet, in metres above its datum radius. |
| `canopy_height` | 1 | 0 to 5 | Height multiplier of the far canopy layer. |
| `time_of_day` | 9.5 h | 0 to 24 | Hour of the day at the home planet's spawn site. Values outside wrap around. Setting it moves the simulation clock within the current day; while the clock runs, the value follows it. |
| `time_scale` | 1 | -100,000 to 100,000 | Speed of the simulation clock. 1 is real time, 0 freezes the sky, 60 makes a day last 24 minutes. Scenes saved with 0 stay frozen. |
| `day_length_minutes` | 0 | 0 to 100,000 | Real minutes that one day of the home planet takes at `time_scale` 1. 0 = real time (24 hours on Terra). 20 gives 20-minute days. |
| `gravity_scale` | 1 | 0 to 100 | Multiplies all gravity. 1 is what the bodies' masses give. |
| `player_gravity_scale` | 2 | 0 to 100 | Extra factor on gravity for the walking player. 2 gives a firm jump; 1 is realistic. |
| `air_drag` | on | | Air slows moving things: terminal velocity when falling, and orbits inside an atmosphere decay. |
| `foot_ik` | on | | Foot IK for entities with `foot_ik: true`: feet stand on the ground and props, turned to the slope, hips lowered, no sliding ([IK.md](IK.md)). Off turns it off everywhere. |
| `fog_density` | 0.00005 /m | 0 to 0.01 | Fog density at ground level. |
| `fog_falloff` | 0.0018 /m | 0 to 1 | How fast fog thins with height. |
| `weather_regional` | on | | Every place has its own weather from its climate and the clock: deserts mostly clear, rainforest with showers and afternoon storms, fronts drifting east over the temperate lands, grey skies over taiga and tundra with snow in the cold season. The place the camera is in sets `cloud_cover`, `rain` and `snow` every frame, and the clouds everywhere else show their own place's weather (from orbit too). Setting `cloud_cover`, `rain` or `snow` yourself, or a weather preset, turns it off and that weather covers the planet; `weather regional` turns it back on. `get_sky` shows the weather where the camera is. |
| `weather_auto` | off | | Weather changes by itself as the clock runs: fair spells, cloud building, rain and storms with rising wind, morning fog. It sets `cloud_cover`, `rain`, `fog_density` and `wind` every frame. `weather changing` turns it on, any other weather preset turns it off. The same clock time always gives the same weather. |
| `season` | 1 | 0 to 4 | Season of the northern hemisphere: 0 spring, 1 summer, 2 autumn, 3 winter. The southern hemisphere is half a year on (setting 3 is midsummer there). In warm country the seasons fade out, by the climate's temperature: no leaf fall or straw in the tropics, which have a dry season instead (in the local winter the savanna and the dry woods go to straw and tan; the rain forest and the equator itself stay green). In winter snow lies where the climate is cold enough (boreal and colder, and mountains) and the snow line comes some 800 m down the mountains. Plants near you follow the season where you are; the land follows each place's own. Fractions blend (2.6 is late autumn with the leaves coming down) and values outside wrap round (4 = spring). Oak, birch, beech, maple, willow, larch, bushes and saplings leaf out pale green in spring, turn tree by tree in autumn (birch yellow, maple orange and red, oak russet) and stand bare in winter, oak and beech holding some dead leaves; conifers, palms, cacti and rainforest trees do not change. Grass, ferns and flowers go from fresh green to straw and are shorter in winter. Console: `season autumn`, `season 2.6`. The weather's snow is separate (`snow`, `snow_cover`). The ground under the grass and the far canopy layer beyond `tree_distance` follow too. |
| `season_auto` | off | | The season follows the home planet round its orbit: one cycle of spring, summer, autumn and winter a year, with midsummer on day 0 of the clock. It sets `season` every frame and leaves `snow` and `snow_cover` alone. Console: `season auto`; naming a season turns it off. |
| `snow` | 0 | 0 to 1 | How hard it snows: 0 none, 1 heavy snowfall. Flakes drift with the wind and the air thickens. It builds up on the ground, roofs, cars and trees within minutes and melts where it is not freezing (`snow_speed`). `weather snow` and `weather blizzard` set it together with cloud, fog and wind. |
| `snow_cover` | 0 | 0 to 1 | Snow that lies whatever the weather: 0 only what has fallen, 1 everything open to the sky is white. Setting it also sets what lies now (0 clears it). Thin cover whitens flat open ground first; steep and sheltered places stay bare longest. |
| `snow_speed` | 1 | 0 to 100 x | How fast snow builds up and melts. 1: heavy snowfall lays two centimetres a minute, so the ground is white within a few minutes, and it thaws over a quarter of an hour or more where it is not freezing, faster in sun and rain. 0 holds what lies. `get_sky` shows the depth under `weather.snow_lying`. |
| `lightning` | 1 | 0 to 2 | How much lightning heavy rain carries: 0 none, 1 natural (a strike every several seconds in a storm, with restrikes), 2 holds one flash on so a screenshot can catch it. |
| `rain` | 0 | 0 to 1 | How hard it rains: 0 dry, 1 a downpour. Rain falls, open ground is wet and shiny and the air is thick. `set_settings {"weather": "rain"}` (console `weather rain`) sets cloud cover, rain, fog and wind together: clear, fair, cloudy, overcast, drizzle, rain, storm, fog, snow, blizzard, changing (see `weather_auto`), or regional (see `weather_regional`, the default). |
| `wetness` | -1 | -1 to 1 | How wet surfaces are. -1 follows the rain: open surfaces soak within a minute or two of rain and dry over about a quarter of an hour after it stops (faster in sun and wind); porous stone, brick and soil darken most, smooth surfaces get a glossy film. 0 to 1 holds that wetness whatever the weather (1 soaked, with puddles). `get_sky` shows the wetness now. See [RENDERING.md](RENDERING.md#wet-weather-and-puddles). |
| `puddles` | true | | Puddles in the low spots of level ground, roads, cobbles and paving while surfaces are wet: near-mirror water reflecting the sky and, near the camera, the scene (ray traced where the GPU can), ringed by raindrops while it rains. |
| `cloud_cover` | 0.35 | 0 to 1 | How much of the sky is cloud: 0 clear, 0.35 fair-weather cumulus (default), 1 overcast, which also hides the sun and greys the light. |
| `mist` | 0.0018 /m | 0 to 0.05 | Mist density near the ground; it catches sun shafts. 0 turns volumetric light off. |
| `exposure` | 1 | 0.01 to 20 | Exposure multiplier before tone mapping (on top of automatic exposure). |
| `saturation` | 1.05 | 0 to 3 | Colour saturation. 1 is neutral. |
| `wind` | 1 | 0 to 10 | Wind strength: vegetation sway, gusts, the sea's chop and whitecaps, the height of the swell (about 0.5 m crest to trough at 1, 4 m at 4 and above) and of the surf on the beaches. |

### Camera and character

Saved in scenes, so a game decides its camera and how its player moves. Details in [CHARACTER.md](CHARACTER.md).

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| `view` | `first` | `first`, `third`, `iso`, `top`, `side` | Camera rig: the player's eyes, over the shoulder of the player's character (`1p` / `3p` accepted; `Tab` switches), or the 2.5D views. |
| `view_distance` | 45 m | 5 to 2,000 | Camera distance in the 2.5D views. |
| `cam_distance` | 3.4 m | 0.5 to 20 | Third person: head to camera (the mouse wheel changes it). |
| `cam_height` | 0.95 | 0.2 to 1.6 | Third person: height of the orbit point, as a fraction of the eye height. |
| `cam_shoulder` | 0.55 m | 0 to 3 | Third person: side offset over the shoulder. |
| `cam_aim_distance` | 1.9 m | 0.3 to 10 | Third person: camera distance while aiming. |
| `cam_aim_shoulder` | 0.75 m | 0 to 3 | Third person: side offset while aiming. |
| `cam_aim_fov` | 50° | 10 to 120 | Third person: field of view while aiming. |
| `cam_sprint_fov` | 6° | 0 to 30 | Third person: extra field of view at full sprint. |
| `cam_lead` | 0.45 m | 0 to 3 | Third person: how far the view leads the character at full sprint. 0 = off. |
| `cam_recenter` | 1.2 s | 0 to 20 | Third person with a gamepad: time without touching the look stick before the camera swings behind a moving character. 0 = never. |
| `cam_handheld` | 0 | 0 to 1 | Third person: movement of a hand-held camera. |
| `cam_smoothing` | 0.12 s | 0 to 1 | Third person: how long the camera takes to settle. 0 = rigid. |
| `cam_pitch_min` / `cam_pitch_max` | -70° / 60° | -89 to 0 / 0 to 89 | Third person: look limits. |
| `cam_collision` | on | | Third person: pull the camera in when terrain, trunks, rocks or entities block the view of the character. |
| `char_walk_speed` | 1.7 m/s | 0.1 to 30 | Third person: walking pace (`Alt`, or a lightly pushed stick). |
| `char_run_speed` | 4.2 m/s | 0.1 to 30 | Third person: default pace. |
| `char_sprint_speed` | 7 m/s | 0.1 to 40 | Third person: sprint (`Shift`). |
| `char_crouch_speed` | 1.6 m/s | 0.1 to 20 | Third person: crouched. |
| `char_aim_speed` | 2.6 m/s | 0 to 30 | Third person: fastest pace while aiming. 0 = no limit. |
| `char_accel` / `char_decel` | 18 / 22 m/s² | 0.5 to 200 | Third person: speeding up and slowing down on the ground. |
| `char_air_control` | 0.25 | 0 to 1 | Third person: steering in the air, as a fraction of `char_accel`. |
| `char_jump_speed` | 5.6 m/s | 0 to 30 | Third person: upward speed of a jump. |
| `char_turn_rate` | 720°/s | 30 to 5,000 | Third person: how fast the character turns to face its movement. |
| `char_coyote_time` | 0.15 s | 0 to 1 | Third person: a jump still works this long after walking off an edge. |
| `char_jump_buffer` | 0.15 s | 0 to 1 | Third person: a jump pressed this long before landing happens on landing. |
| `char_slope_limit` | 48° | 5 to 89 | Third person: steepest walkable ground; steeper slides. |
| `char_crouch_height` | 1.15 m | 0.5 to 1.72 | Third person: eye height crouched. |
| `char_interactions` | on | | Third person: the `{interact}` prompt for doors, seats, vehicles, pickups and people, stepping over and vaulting ([INTERACTIONS.md](INTERACTIONS.md)). |
| `ragdoll_fall_height` | 8 m | 0 to 1,000 | Third person: a fall from higher knocks the player down as a rag doll; 0 never ([RAGDOLL.md](RAGDOLL.md)). |
| `ragdoll_vehicle_speed` | 4 m/s | 0 to 100 | A car touching a character faster than this knocks it down; 0 never. |
| `ragdoll_knockdown` | 2.5 m/s | 0 to 50 | A push of a powered rag doll's whole body above this knocks it down. |

## Quality settings

These trade image quality against speed. Presets set them; the player's choice is remembered.

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| `tree_distance` | 5000 m | 100 to 20,000 | Radius in which individual trees are streamed. Memory grows with the square of this. |
| `ground_distance` | 220 m | 16 to 1,000 | Radius for ground cover (ferns, bushes, rocks, flowers). |
| `world_streaming` | true | | Unload the entities of cells far from the camera into the world store and bring them back as it nears. See [WORLD_STREAMING.md](WORLD_STREAMING.md). |
| `cell_size` | 256 m | 32 to 4,096 | Width of a world-streaming cell. Changing it brings every stored entity back and starts again. |
| `stream_radius` | 1500 m | 100 to 50,000 | Cells within this distance are live; clamped to `ground_distance` .. `tree_distance`; unloading starts at 1.25 times it. |
| `stream_lookahead_s` | 4 s | 0 to 60 | Cells the camera reaches within this time at its speed load too, ahead first. |
| `world_memory_mb` | 512 | 1 to 1,000,000 | RAM for unloaded cells; past it the least recently used go to `cache/world/`. |
| `live_entity_budget` | 60,000 | 100 to 10,000,000 | Most live entities; past it the live radius shrinks (`get_state` `world.budget_limited`). |
| `stream_apply_per_frame` | 20,000 | 1 to 10,000,000 | Most entities brought live per frame (whole cells, at least one a frame). |
| `grass_distance` | 55 m | 0 to 300 | Radius for blades of grass; a simpler far sward goes on to 3.2 times as far (200 m at most). 0 turns grass off. |
| `lod0` | 45 m | 1 to 2,000 | Distance up to which trees use the full-detail mesh. |
| `lod1` | 170 m | 1 to 5,000 | Distance up to which trees use the reduced mesh. |
| `lod2` | 600 m | 1 to 20,000 | Distance up to which trees use the crossed impostor; a single billboard beyond. |
| `lod_jitter` | 0.12 | 0 to 0.5 | Random spread of each plant's LOD switch distance. |
| `tree_thin_pixels` | 4 px | 0 to 64 | Trees smaller than this on screen are thinned out and the rest enlarged. 0 = off. |
| `tree_thin_min_keep` | 0.08 | 0.01 to 1 | Smallest fraction of far trees that is kept. |
| `shadow_resolution` | 2048 px | 512 to 8,192 | Size of each of the four shadow cascades. |
| `shadow_distance` | 700 m | 10 to 5,000 | How far shadows reach. |
| `shadow_strength` | 1 | 0 to 1 | 0 = no shadows, 1 = full shadows. |
| `shadow_update_near` | 2 frames | 1 to 16 | Re-render the second shadow cascade every n-th frame. |
| `shadow_update_mid` | 2 frames | 1 to 16 | Re-render the third shadow cascade every n-th frame. |
| `shadow_update_far` | 4 frames | 1 to 32 | Re-render the fourth shadow cascade every n-th frame. |
| `shadow_lod_bias` | 1 | 0.25 to 8 | Detail of shadow casters: lower is more detailed. |
| `shadow_far_lod_bias` | 2.5 | 0.25 to 16 | Extra detail reduction for the farthest shadow cascade. |
| `shadow_min_texels` | 2 | 0 to 32 | Casters smaller than this in the shadow map are skipped. |
| `raytracing` | true | | Ray-traced sun shadows on GPUs that can ray trace (see [RENDERING.md](RENDERING.md#ray-traced-shadows)). Ignored elsewhere. |
| `rt_distance` | 250 m | 0 to 2,000 | How far plants and props cast ray-traced shadows; the cascades beyond. Terrain is traced at any distance. The presets set it (low 80, medium 150, high 250, ultra 400, extreme 600). |
| `sun_angle` | 0.53° | 0 to 10 | Angular diameter of the sun: the width of penumbrae, traced or from the cascades. 0.53 is the real Sun. |
| `rt_denoise` | on | on/off | Denoise the ray-traced sun shadows: accumulate the rays over frames and filter them along surfaces, so penumbrae are smooth instead of grainy. Shadows of moving things are a frame late. Needs `raytracing`. |
| `gi` | on | on/off | Global illumination from ray-traced light probes (sky light, shade under trees, bounced light). Needs `raytracing` and a GPU that can ray trace. |
| `gi_probes` | 2048 | 64 to 49,152 | Light probes refreshed a frame. The presets set it (low 512, medium 1024, high 2048, ultra 4096, extreme 8192). |
| `gi_bounce` | 2 | 0 to 4 | Strength of the bounced light; 1 is as traced, which leaves dense woods very dark. What it adds above 1 is grey light at the bounce's brightness, so the shade does not turn twice as green. |
| `rt_reflections` | on | on/off | Ray-traced reflections on glossy surfaces (wet streets, puddles, glass, car paint, metal, polished floors, water): one ray a pixel spread by roughness and averaged by TAA; hits on screen take the picture's colour, others are shaded plainly. Off: puddles and water mirror only what is on screen. Needs `raytracing`. See [RENDERING.md](RENDERING.md#ray-traced-reflections). |
| `rt_reflection_roughness` | 0.35 | 0 to 1 | Surfaces whose own (dry) roughness is below this trace their reflection (fading in from 0.7 of it); rougher ones reflect the sky. Wet streets, paving and roofs trace through their film of water (roughness 0.12) whatever their own roughness, while the limit is above 0.12; turf, brick and walls get little or none. |
| `rt_reflection_distance` | 150 m | 0 to 2,000 | How far from the camera surfaces trace their reflection. The presets set it (low 60, medium 100, high 150, ultra 250, extreme 400). |
| `rt_reflection_plants` | on | on/off | Trees and bushes show in ray-traced reflections, their leaf cards cut out by texture. |
| `max_lights` | 2048 | 0 to 4,096 | Most local lights (lamps, signs, fires, headlights) shading a frame, nearest first. The presets set it (low 512, medium 1024, high 2048, ultra and extreme 4096). See [RENDERING.md](RENDERING.md#local-lights-clustered). |
| `clustered_lights` | on | on/off | Sort the local lights into 16 x 9 x 24 view clusters on the GPU so each pixel shades only the lights that reach it. Off: every pixel loops over the 64 nearest. |
| `local_shadows` | on | on/off | Shadows of local lights that have `shadows` (street lights, lamps, lanterns, torches, spots, camp fires, fires; not candles, neon or vehicle lamps). Ray traced on GPUs that can (with `raytracing`), else shadow maps. See [RENDERING.md](RENDERING.md#shadows-of-local-lights). |
| `local_shadow_lights` | 4 | 0 to 8 | With ray tracing: how many shadow-casting lights at each pixel, the brightest there, are shadowed (one ray each). The presets set it (low 1, medium 2, high 4, ultra and extreme 8). |
| `local_shadow_maps` | 4 | 0 to 8 | Without ray tracing: how many shadow-casting lights, the nearest in view, get shadow maps (six 512 x 512 faces, or one for a spot up to 150 degrees). Redrawn only when the light or an entity in its reach moves, at most 12 faces a frame. The presets set it (low 1, medium 2, high 4, ultra and extreme 8). |
| `texture_size` | 4096 px | 256 to 8,192 | Largest side of model and vehicle textures (8K at most). Presets: low 1K, medium 2K, high 4K, ultra and extreme 8K. |
| `texture_budget` | 2048 MB | 64 to 32,768 | GPU memory for model and vehicle textures, counted compressed; textures not seen lately lose their top mip levels first. Presets: 512 MB to 6 GB. |
| `texture_compression` | true | true / false | Block-compress model and vehicle textures (BC7 colour, BC5 normal, BC4 one-channel) where the GPU has BC formats: an 8K map with mips is 85 MB instead of 341 MB. DDS files in BC formats go up as they are; encoded textures are cached in `cache/pbr/`. |
| `texture_streaming` | true | true / false | Mip streaming: small levels (256 px) first, then larger levels a level at a time, the models largest on screen first. |
| `glass_refraction` | true | | See-through glass: car windows (the interior and the world behind), bus shelters, lantern glass and glTF `BLEND` materials, drawn after the opaque scene with refraction, tint by thickness and Fresnel reflection. Building windows keep their rooms. Off: that glass is a dark mirror as before. See [RENDERING.md](RENDERING.md#glass-and-refraction). |
| `entity_min_pixels` | 1.5 px | 0 to 32 | Entities smaller than this on screen are not drawn; just above it they dissolve out. 0 = draw all. |
| `entity_budget` | 131,072 | 1,024 to 1,048,576 | Most entity instances drawn per frame; past it the largest on screen are kept. |
| `entity_shadow_pixels` | 3 px | 0 to 64 | Entities smaller than this on screen cast no shadow (casters must also cover `shadow_min_texels` in their cascade). |
| `cloud_shadows` | true | true / false | The clouds cast shadows that drift with them over the ground, plants, entities and water, and shape the mist's sun shafts. A compute pass marches the clouds towards the sun over 24 km round the camera each frame. Weaker as the sky closes over (overcast already dims the sun). See [RENDERING.md](RENDERING.md#cloud-shadows-and-light-shafts). |
| `cloud_shadow_resolution` | 512 px | 64 to 2,048 | Texels on a side of the cloud shadow map (512: 47 m a texel). Presets: low 256, medium and high 512, ultra and extreme 1024. |
| `skin_sss` | true | | Skin shading for materials marked as skin (glTF name *skin*, `KHR_materials_diffuse_transmission`, or entity `data.shading: "skin"`): pre-integrated subsurface scattering reddens terminators and shadow edges on curved parts, two specular lobes, and thin parts (ears) glow red against the sun. Off: plain shading. See [RENDERING.md](RENDERING.md#skin-hair-and-layered-materials). |
| `hair_shading` | true | | Hair shading for materials marked as hair or fur (glTF name *hair*, *fur*, *beard*, `KHR_materials_anisotropy` on a non-metal, or `data.shading: "hair"`): two shifted highlights along the strands, light through the hair against the sun, and dithered cut-outs that TAA smooths. Off: plain shading and hard cut-outs. |
| `material_layers` | true | | Clear coat (`KHR_materials_clearcoat`, car paint) and sheen (`KHR_materials_sheen`, velvet and cloth) layers, and an entity's dirt (`data.dirt` 0..1), all reacting to wetness. Off: plain shading. |
| `ao` | 1 | 0 to 2 | Screen-space ambient occlusion strength. 0 turns it off. |
| `sky_occlusion` | 1 | 0 to 1 | Soft ambient shade under trees from a top-down map of the canopy. 0 turns the map off. |
| `bounce` | 1 | 0 to 4 | Screen-space bounce light strength. |
| `taa` | true | | Temporal anti-aliasing. |
| `shadow_caster_culling` | true | | Leave out of the shadow maps the trees and buildings whose shadow the camera cannot see. |
| `occlusion_culling` | true | | Skip vegetation, and clusters of buildings and props, hidden behind what was drawn last frame. |
| `meshlets` | false | true / false | Draw buildings, props, vehicles and imported models through GPU cluster culling: each mesh is cut into clusters of up to 124 triangles, and a compute pass keeps only those in view, facing the camera, not hidden and not too small, for the camera and shadow cascades 0 to 2, in a few indirect draws. The same picture; off (the default) draws each mesh with its own instanced call. Off by default: on an RTX 4090 at street level in a city the cluster draw cost 0.2 ms more GPU time than it saved (8.1 vs 7.6 ms frame), though it cuts draw calls and triangles. See [RENDERING.md](RENDERING.md#entity-clusters-meshlets). |
| `render_thread` | true | | In the game window, draw each frame on a thread of its own while the main thread moves the world for the next one. The same picture, faster where the processor holds the frame up. |
| `ground_cache` | true | | Keep each ground patch's vertices between frames and refresh only those the camera has moved against, the bed under the water likewise, and the grass's tufts until the camera has moved a step. The same picture for far less work; off works them all out again every frame. |
| `depth_prepass_lods` | 3 | 0 to 4 | Depth pre-pass for this many of the nearest vegetation LODs. 0 = off. |
| `render_scale` | 1 | 0.25 to 2 | Internal resolution as a fraction of the window: below 1 is faster, above 1 supersamples. Names work too: `native` 1, `ultra_quality` 0.77, `quality` 0.67, `balanced` 0.58, `performance` 0.5, `ultra_performance` 0.33. See [RENDERING.md](RENDERING.md#upscaling-render-scale-taau-and-dlss). |
| `upscaler` | taau | taau, dlss, off | How a frame rendered below the window's size reaches it: `taau` temporal upscaling (the history at the window's resolution), `dlss` NVIDIA DLSS (builds with the `dlss` feature, Vulkan, RTX; otherwise taau), `off` TAA at the internal size and a plain stretch. |
| `msaa` | 4 | 1 or 4 | Anti-aliasing samples. **Takes effect after a restart.** |

## Display settings

These are personal taste. The player's choice is remembered.

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| `fov` | 70° | 10 to 150 | Vertical field of view. |
| `tonemap` | `agx` | `agx` or `aces` | Tone curve: AgX (filmic, keeps colour in bright areas) or ACES (more contrast). |
| `bloom` | 0.05 | 0 to 0.3 | Glow around very bright areas. |
| `contrast` | 1.06 | 0.5 to 2 | Image contrast. 1 is neutral. |
| `sharpen` | 0.4 | 0 to 1 | Sharpening after anti-aliasing. |
| `vignette` | 0.25 | 0 to 1 | Darkening towards the corners. |
| `white_balance` | 0.15 | -1 to 1 | Colour temperature: -1 cool, +1 warm. |
| `exposure_speed` | 1.5 /s | 0.05 to 20 | How fast the automatic exposure adapts. |
| `hdr_output` | auto | auto, on, off | HDR output on an HDR display. `auto`: on when the window's surface offers an HDR format (scRGB, else HDR10) and the display is in HDR mode (Windows HDR on); `on`: whenever the surface offers one; `off`: SDR. Screenshots stay SDR. See [RENDERING.md](RENDERING.md#hdr-output). |
| `hdr_peak_nits` | 1000 | 0 to 10,000 | The brightest the picture gets on an HDR display (sun, glints, sunlit cloud). 0 = the peak the display reports (Windows), else 1000. |
| `hdr_paper_white` | 200 | 0 to 1,000 | Brightness of white (paper, menus, HUD text) on an HDR display; the picture below it is as in SDR. 0 = the system's SDR content brightness (Windows), else 200. |
| `vsync` | false | | Sync to the display refresh rate. **Takes effect after a restart.** |
| `hud` | true | | Show the stats HUD (`F3`). The minimap and the game's own HUD stay when it is off. |
| `hud_scale` | 1 | 0.7 to 1.5 | Size of the game's HUD, prompts and minimap. Also in the Esc menu. |
| `subtitle_scale` | 1 | 0.8 to 2 | Size of dialogue and subtitles. Also in the Esc menu. |
| `rumble` | 1 | 0 to 1 | Strength of gamepad rumble; 0 is off. Also in the Esc menu. See [INPUT.md](INPUT.md#rumble). |
| `volume` | 0.8 | 0 to 1 | Master volume. 0 is silent. |
| `volume_ambience` | 1 | 0 to 1 | Wind, rain, thunder, leaves, water, birds and insects. |
| `volume_effects` | 1 | 0 to 1 | Footsteps, shots, blasts, impacts, doors, crowds, falling trees, splashes. |
| `volume_music` | 0.7 | 0 to 1 | Music played by games. |
| `volume_ui` | 0.6 | 0 to 1 | Interface sounds. See [AUDIO.md](AUDIO.md). |
| `volume_dialogue` | 1 | 0 to 1 | Characters speaking and narration. |
| `volume_vehicles` | 0.9 | 0 to 1 | Vehicle engines, tyres, horns and sirens. |
| `headphones` | off | on or off | Place sounds for headphones: the far ear hears them later and duller, as it does with a head in between. Off is for loudspeakers. |

What the rendering settings do is explained in [RENDERING.md](RENDERING.md).

## What is saved, and what wins at start-up

**The player's settings file.** `autbot_settings.json`, next to where the engine is started, holds the quality
and display settings and the window choices (size, fullscreen, whether to show the controls at start). It is
written when you change something in the menu or the console. Changes made through the agent API are *not*
written to it. `--settings FILE` uses another file. Delete the file to return to the defaults.

**Scenes.** `save_scene` writes every setting into the scene.

**At start-up**, later entries override earlier ones:

1. built-in defaults
2. the settings file
3. the settings of the scene given with `--scene`
4. the quality and display choices from the settings file (so a scene does not change the player's quality)
5. `--preset`
6. `--set key=value`
7. `--time`

**While running**, `load_scene` (and the console command `load`) with a scene that has a `settings` object
replaces *all* current settings by the scene's, starting from the defaults. Scenes meant to be shared should
leave `settings` out (settings a partial object does not mention go back to their defaults); the example
scripts remove it before saving.
