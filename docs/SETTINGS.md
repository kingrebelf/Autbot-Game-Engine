# Settings

Every setting, its default, what it does, and what the quality presets change.
The definitions are in `src/settings.rs`; `autbot.exe call get_settings` prints the live values.

<!-- UPDATE-AFTER-MERGE: the perf branch adds presets and a render scale setting; the lighting
     branch adds GI / fog / TAA settings; the planet branch replaces world_size and water_level.
     Rebuild every table on this page from src/settings.rs (struct Settings, Default, apply_preset)
     and from `autbot.exe call get_settings` of the merged build. -->

## Ways to change a setting

| Where | How |
| --- | --- |
| In the game | Console: `set tree_distance 5000`, `get fov`, `settings`, `preset ultra` |
| Agent API | `set_settings {"tree_distance": 5000}` or `{"preset": "ultra"}`; `get_settings` |
| Command line | `--preset ultra`, `--set tree_distance=5000` (repeatable), `--time 18.5` |
| Settings file | `autbot_settings.json` in the working directory, or `--settings FILE` |
| Scene file | The `settings` block (replaces all settings; see [SCENES.md](SCENES.md#settings)) |

All settings except `msaa` take effect immediately. The engine never writes a settings file; changes made while it
runs last until it closes unless you save a scene.

A settings file is a JSON object with any subset of the fields below. Fields you leave out keep their defaults:

```json
{ "fov": 80, "vsync": true, "tree_distance": 4000 }
```

**Values are not range-checked.** The engine accepts any number of the right type. The "sensible range" column
below is guidance; values far outside it can cost a lot of memory or look wrong.

## World

| Setting | Type | Default | Sensible range | Effect |
| --- | --- | --- | --- | --- |
| `seed` | integer | 1337 | 0 to 4294967295 | Seed of the whole world. Changing it regenerates terrain and vegetation. The console command `seed <n>` also respawns the player. |
| `planet_radius` | metres | 320000 | 2000 to 100000000 | Radius of the home planet of the default star system. Changing it rebuilds the universe and respawns the player. |
| `world_size` | metres | 80000 | 1000 to 250000 | Only used when a scene saved by the old flat-world engine is loaded, to re-base its heights onto the planet. |
| `water_level` | metres | 40 | 0 to 150 | Height of lakes, rivers and the sea. Rivers are carved to 5 m below it; trees start 1.5 m above it. |

## View distances

| Setting | Type | Default | Sensible range | Effect |
| --- | --- | --- | --- | --- |
| `tree_distance` | metres | 3000 | 500 to 8000 | Radius in which individual trees are loaded and drawn. Beyond it the forest is the canopy layer of the terrain. The biggest cost in memory and frame time. |
| `ground_distance` | metres | 220 | 60 to 500 | Radius for bushes, ferns and rocks. |
| `grass_distance` | metres | 55 | 0 to 126 | Radius of the grass. 0 turns grass off. Values above 126 have no further effect (the grass grid is limited to 600 x 600 tufts). |
| `lod0` | metres | 45 | 10 to 150 | Distance at which trees switch from full detail (LOD0) to reduced detail (LOD1). |
| `lod1` | metres | 170 | `lod0` to 600 | Distance of the switch from LOD1 to the voxel crown (LOD2). |
| `lod2` | metres | 600 | `lod1` to 2000 | Distance of the switch from LOD2 to the 12-triangle crown (LOD3). |
| `canopy_height` | factor | 1.0 | 0 to 2 | Height of the far canopy layer relative to its normal 15 to 20 m. 0 makes distant forest flat. |

LOD distances are multiplied by each tree's size, so large trees keep their detail further out.
Ground cover has two LODs and switches at a quarter of `ground_distance`.

Changing `tree_distance` or `ground_distance` rebuilds the GPU instance pool and reloads all vegetation.
The pool needs 16 KB per tile slot:

| `tree_distance` / `ground_distance` | Tile slots | Instance pool |
| --- | --- | --- |
| 1200 / 110 (low) | 534 | 9 MB |
| 2000 / 160 (medium) | 1290 | 21 MB |
| 3000 / 220 (high) | 2601 | 42 MB |
| 5000 / 320 (ultra) | 6894 | 113 MB |

## Lighting and atmosphere

| Setting | Type | Default | Sensible range | Effect |
| --- | --- | --- | --- | --- |
| `time_of_day` | hours | 9.5 | 0 to 24 | Sun position. 6 is sunrise, 12 noon, 18 sunset; at night a dim moon lights the scene. Values wrap around. |
| `time_scale` | factor | 0 | 0 to 3600 | Game seconds per real second for the day cycle. 0 freezes the sun, 1 is real time, 3600 is one hour per second. |
| `fog_density` | per metre | 0.00005 | 0 to 0.001 | Fog density at water level. |
| `fog_falloff` | per metre | 0.0018 | 0.0005 to 0.01 | How quickly fog thins with height. Larger values keep fog low. |
| `exposure` | factor | 0.6 | 0.2 to 2 | Overall brightness before tone mapping. The engine also raises exposure automatically under dense canopy and at night. |
| `saturation` | factor | 1.05 | 0 to 1.5 | Colour saturation after tone mapping. 0 is greyscale. |
| `wind` | factor | 1.0 | 0 to 3 | Strength of the wind animation on trees and grass. |
| `shadow_resolution` | pixels | 2048 | 512 to 4096 | Size of each of the four shadow cascades. Applied immediately. |
| `shadow_distance` | metres | 700 | 100 to 2000 | How far from the camera shadows are drawn. The cascades end at 3.5 %, 11 %, 32 % and 100 % of it. |
| `shadow_strength` | factor | 1.0 | 0 to 1 | 0 disables the darkening from shadows; 1 is full shadows. |

## Output

| Setting | Type | Default | Values | Effect |
| --- | --- | --- | --- | --- |
| `msaa` | integer | 4 | 1 or 4 | Multisample anti-aliasing. **Read only at start-up**: set it with `--set msaa=1`, a settings file, or a preset on the command line. Changing it later prints a note and does nothing. |
| `fov` | degrees | 70 | 30 to 110 | Vertical field of view. Mouse sensitivity scales with it. |
| `vsync` | boolean | false | | Synchronise to the display. Read when the window opens; set it on the command line or in a settings file. Without it the engine renders as fast as it can. |
| `hud` | boolean | true | | Show the HUD in the window (also toggled with F1). Screenshots have their own `hud` parameter. |

## Presets

A preset sets nine values and leaves everything else alone. `high` is the built-in default.

| Setting | `low` | `medium` | `high` | `ultra` |
| --- | --- | --- | --- | --- |
| `tree_distance` | 1200 | 2000 | 3000 | 5000 |
| `ground_distance` | 110 | 160 | 220 | 320 |
| `grass_distance` | 25 | 40 | 55 | 80 |
| `lod0` | 25 | 35 | 45 | 70 |
| `lod1` | 90 | 130 | 170 | 260 |
| `lod2` | 300 | 450 | 600 | 1000 |
| `shadow_resolution` | 1024 | 2048 | 2048 | 4096 |
| `shadow_distance` | 300 | 500 | 700 | 1000 |
| `msaa` | 1 | 4 | 4 | 4 |

Because `msaa` is only read at start-up, switching presets in a running game changes everything except
anti-aliasing. `preset low` in the console keeps 4x MSAA if the game started with it.

| | |
| --- | --- |
| ![low preset](images/preset_low.jpg) | ![ultra preset](images/preset_ultra.jpg) |
| `low`: trees to 1.2 km | `ultra`: trees to 5 km |

Measured cost of each preset: [PERFORMANCE.md](PERFORMANCE.md).

## Things that are not settings

These are fixed in the code of version 0.1.0:

- Player speeds, gravity and eye height (speeds can be changed for the session with the `speed` command).
- The port (command line `--port`) and window size (`--size`, `--fullscreen`).
- Tile sizes (128 m for trees, 64 m for ground cover), the 1024-instance limit per tile, and the species list.
- Terrain shape parameters (see [WORLD_GENERATION.md](WORLD_GENERATION.md)).
