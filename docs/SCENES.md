# Scene files

A scene is one JSON file that holds everything that differs from the default procedural world: the star system,
settings, terrain edits, entities, global scripts and the player's position. Terrain and vegetation are never
stored; they are regenerated from the recipes and seeds.

## Contents

- [Saving and loading](#saving-and-loading)
- [Structure](#structure)
- [Loading rules](#loading-rules)
- [`universe`](#universe)
- [`settings`](#settings)
- [`terrain_edits`](#terrain_edits)
- [`entities`](#entities)
- [`scripts`](#scripts)
- [`player`](#player)
- [`acoustics`](#acoustics)
- [Writing a scene by hand](#writing-a-scene-by-hand)
- [Scenes in this repository](#scenes-in-this-repository)

## Saving and loading

| Action | Console | Agent API | Command line |
| --- | --- | --- | --- |
| Save | `save my_scene.json` | `save_scene {"path": "my_scene.json"}` | |
| Load | `load my_scene.json` | `load_scene {"path": "my_scene.json"}` or `load_scene {"scene": {...}}` | `autbot.exe --scene my_scene.json` |
| Read without saving | | `get_scene {}` | |
| Compare | | `scene_snapshot {}` then `scene_diff {}` | |

Paths are relative to the engine's working directory and must end in `.json`. Missing folders are created.
Console paths cannot contain spaces.

## Structure

```json
{
  "engine": "autbot",
  "version": "0.1.0",
  "universe": { },
  "settings": { "seed": 1337, "time_of_day": 8.2, "tree_distance": 3000.0 },
  "day": 0.0,
  "terrain_edits": [
    { "x": 1484.0, "z": 2825.0, "radius": 42.0, "falloff": 18.0, "height": 219.9, "kind": 0 }
  ],
  "entities": [
    {
      "id": 1,
      "name": "well",
      "mesh": "cylinder",
      "body": "Terra",
      "position": [1484.0, 0.5, 2825.0],
      "rotation": [0.0, 0.0, 0.0],
      "scale": [2.4, 1.0, 2.4],
      "color": [0.45, 0.44, 0.42],
      "emissive": 0.0,
      "snap_to_ground": true,
      "collider": true,
      "script": "",
      "tags": ["village", "well"],
      "data": null
    }
  ],
  "scripts": [
    { "name": "day_night_timelapse", "source": "fn init() { cmd(\"timescale 900\"); }" }
  ],
  "player": { "body": "Terra", "position": [1490.0, 220.0, 2865.0], "yaw": 7.1, "pitch": 1.0, "mode": "walk" }
}
```

## `build`

A list of tool calls run after everything else has loaded, so a scene can say *what* to build instead of carrying
every entity:

```json
"build": [
  {"method": "plan_settlement", "params": {"era": "medieval", "region": "western_europe", "settlement": "village",
   "x": 0, "z": -1000, "find_site": false, "seed": 7, "build": true, "nav": true}}
]
```

Allowed methods: `plan_settlement`, `plan_city`, `plan_site`, `plan_sites`, `plan_building`, `plan_road`,
`plan_highways`, `plan_railways`, `plan_world`, `build_world_area`, `road_network_build`, `nav_add`, `spawn_npc`, `edit_terrain`. Other keys
in an entry (such as `_what`) are ignored. `load_scene` runs the list before it answers; the game window starts in a
scene first and runs the list one call per frame, so the world is on screen while its towns go up. A failing call
is reported as a warning (`build[i] method: ...`) and the rest still run. Saving the world writes the built
entities, so a saved copy no longer needs the list.

## Loading rules

- **A scene with a `universe` is a whole world, and nothing of the world before stays.** What it does not list is empty:
  entities, terrain edits, scripts, town plans, sites, roads, traffic, navigation, residents, vehicles, felled trees,
  game state, sounds, particles and widgets. (Older scenes without `universe` count as whole when they have both
  `entities` and `terrain_edits`.) Only `settings` stay as they are when the scene has none. To start empty:

      load_scene {"scene": {"universe": {}}}

- **Any other scene is a part.** Every top-level key is optional: a key that is present replaces that part of the world,
  and one that is absent leaves it. A file with only `"scripts"` adds behaviour to whatever is loaded; `"entities": []`
  deletes all entities, and with them the plans of the towns they made up. (Such a scene still gets the default star
  system, see [`universe`](#universe).)
- `plans` holds the plans of towns, cities, highways and sites, as `save_scene` writes them. With them a loaded town keeps
  its interiors, and `get_plan`, `clear_city`, `road_network_build` and the like work on it. Scenes saved before
  this section existed load with their towns, but without the plans.
- Undoing a `load_scene` brings back entities, terrain edits, plans, scripts, settings, felled trees and the star system, but
  not roads, navigation, residents or vehicles. Save first if you want to come back.

- `engine` and `version` are written for information.
- `load_scene` returns `{entities, warnings}`. Warnings name meshes that could not be loaded and scripts that
  did not compile; the same messages go to the console log.
- At start-up (`--scene`), a scene that cannot be read is an error for `shot`, `bench` and `headless`.

## `universe`

The star system: galaxies, systems and bodies, with every body's radius, gravity, orbit, rotation, terrain
preset or recipe, biome, seed and spawn site. `save_scene` writes it in full, which is how custom planets travel
with a scene ([`examples/aqua_planet.json`](../examples/aqua_planet.json) is an example).

| In the file | Meaning |
| --- | --- |
| a full `universe` object | that star system replaces the current one |
| `"universe": {}` | the default star system (Helion, Terra, Selene, Rust) |
| no `universe` key | **legacy scene**, see below |

**Legacy scenes.** Scenes written before the engine had planets have no `universe`. When one is loaded, the
star system is reset to the default and the scene's heights are re-based from the old flat world onto Terra at
its spawn site, so that buildings stand on the ground again. `scenes/vertical_slice.json` is such a scene.
If you write a scene by hand for this build, include `"universe": {}` so that your coordinates are used as written.

The fields of a body are those of `get_body`; see [UNIVERSE.md](UNIVERSE.md) and [PROCGEN.md](PROCGEN.md).

## `settings`

The same object as `get_settings`; every field is listed in [SETTINGS.md](SETTINGS.md).

- **Loaded while the engine runs** (`load`, `load_scene`): the object replaces all settings. Fields you leave
  out go back to their built-in defaults, not to their previous values. That includes quality.
- **Loaded at start-up** (`--scene`): the player's saved quality and display choices, `--preset`, `--set` and
  `--time` are applied after the scene and win.

If a scene should work with whatever quality the user has chosen, leave `settings` out. The scenes in `examples/`
have no `settings` for this reason; the example scripts take the scene with `get_scene` and remove the key
before writing the file.

`day` is the simulation's day counter (it positions the bodies on their orbits).

## `terrain_edits`

A list of circular stamps on the body the player is on, applied in order.

| Field | Meaning |
| --- | --- |
| `x`, `z` | Centre, in the body's site frame (metres east and south of its spawn site). |
| `radius` | Radius of the full-strength area. |
| `falloff` | Width of the blend ring outside the radius. |
| `height` | Flatten: target height. Raise: metres added (negative digs). Clear: unused. |
| `kind` | `0` flatten, `1` raise, `2` clear vegetation only. |

Up to 262,144 edits: `edit_terrain` refuses more, and loading a longer list keeps the first 262,144 and reports a
warning. Loading indexes the whole list once (10,000 edits load in milliseconds), see [TERRAIN_EDITS.md](TERRAIN_EDITS.md). A flatten stamp stores an absolute height, so it only fits the terrain it
was made for.

## `entities`

A list of entity objects. The fields are those of [`spawn_entity`](tools-reference.md#spawn_entity), plus `id`.

| Field | Default when omitted | Notes |
| --- | --- | --- |
| `id` | assigned | A positive integer. Missing, zero or duplicate ids get a new id on load. Scripts and tools refer to entities by id, so set them if you rely on them. |
| `name` | `""` | |
| `mesh` | `"cube"` | Primitive, `tree:<species>`, or a glTF path relative to the working directory. |
| `body` | the player's body | Which planet or moon the entity is on. |
| `position` | `[0, 0, 0]` | Site frame. With `snap_to_ground`, `position[1]` is the height above the terrain. |
| `rotation` | `[0, 0, 0]` | Yaw, pitch, roll in degrees. |
| `scale` | `[1, 1, 1]` | |
| `color` | `[0.8, 0.8, 0.8]` | |
| `emissive` | 0 | |
| `snap_to_ground` | false | Recommended for anything that stands on the terrain: the entity follows the ground if the terrain changes. |
| `collider` | true | |
| `script` | `""` | Rhai source as one JSON string. Newlines inside it are written `\n`. |
| `tags` | `[]` | |
| `data` | `null` | Any JSON. |

Loading entities restarts all scripts (their `init()` runs again). The engine accepts up to 262,144 entities and
draws those big enough on screen, the largest first within `entity_budget`.

## `scripts`

A list of `{ "name": ..., "source": ... }` objects: the global scripts, as installed with `set_script`.
The list replaces all installed global scripts. See [SCRIPTING.md](SCRIPTING.md).

## `player`

| Field | Meaning |
| --- | --- |
| `body` | The body the player is on (default: the home planet). |
| `position` | `[x, y, z]` of the feet, in that body's site frame. |
| `yaw`, `pitch` | View direction in degrees. |
| `mode` | `"walk"`, `"fly"`, `"noclip"` or `"orbit"`. |

Each field is optional. Movement speeds are not saved.

## `acoustics`

`{"zones": [...]}`: the acoustic zones (rooms, halls, caves with their reverb and doors), each as
`define_acoustic_zone` takes it and `list_acoustic_zones` returns it: `name`, `preset`, `params`, `box` or `center`
and `radius`, `portals` and `blend`. Loading a scene with this section replaces the zones. See [AUDIO.md](AUDIO.md).

## Writing a scene by hand

The smallest useful scene needs only what you want to change. This one flattens a site and places a glTF model
on it (a shortened version of [`examples/gltf_import.json`](../examples/gltf_import.json)):

```json
{
  "engine": "autbot",
  "universe": {},
  "terrain_edits": [
    { "x": 2972, "z": -1355, "radius": 34, "falloff": 16, "height": 339.2, "kind": 0 }
  ],
  "entities": [
    {
      "id": 1,
      "name": "cottage_a",
      "mesh": "examples/assets/cottage.gltf",
      "position": [2960, 0, -1363],
      "rotation": [35, 0, 0],
      "snap_to_ground": true
    }
  ],
  "scripts": [],
  "player": { "body": "Terra", "position": [2970, 339.2, -1323], "yaw": 5, "pitch": 3, "mode": "walk" }
}
```

![examples/gltf_import.json](images/gltf_import.jpg)

Checklist for hand-written scenes:

1. `"universe": {}` unless you describe your own star system.
2. Get heights from `query_terrain` rather than guessing, or use `snap_to_ground`.
3. A unique positive `id` on every entity you want to refer to.
4. No `settings` unless you mean to replace all settings.
5. Leave out the parts that should be empty: with a `universe`, nothing of the world before stays.
6. Load it and read the `warnings` in the result (or `console_log`) for mesh and script errors.

## Scenes in this repository

| File | Content |
| --- | --- |
| `scenes/showcase.json` | The start world (`Play Autbot.bat`, `play.sh`): Terra simulated from its seed (preset `simulated`, seed 3, [PLANETS.md](PLANETS.md)) with every Earth biome in flowing regions of mixed sizes round the start (`climate.showcase_km` 2.5): a wood by a river 4 km from the coast, all 27 biomes within about 7 km, peaks of 1,775 m to the north-west, and a `build` list that raises seven towns of different eras and regions when it loads, each on ground that suits it (the Roman town in open dry woods, the desert town by the river in the sand basin, the Edo town in the rainforest...), and about 40 km of road between them ([HIGHWAYS.md](HIGHWAYS.md)); the player starts in a glade facing the peaks. |
| `scenes/modern_world.json` | One present-day world (`Play Modern World.bat`, `Play Modern World.command`) on the land of the start world: the capital Port Meridian (300,000 people, with its port, airport and industry), the cities Eastbrook and Northgate, five towns from the sea to the desert, the highways between all of them and four railway lines that call at all of them. See [The modern world](#the-modern-world). |
| `scenes/vertical_slice.json` | A cabin, a watchtower, a bobbing lantern and a planted oak in a flattened forest clearing. A legacy scene with a full `settings` block. The launchers used to start in it. |
| `scenes/species_lineup.json` | One of each of the 24 vegetation archetypes in a row. |
| `examples/village_meadow.json` | Six cottages, a well and flickering lanterns on a flattened meadow; 40 entities, built by `examples/build_village.ps1`. |
| `examples/gltf_import.json` | Three instances of a generated glTF cottage and a planted oak. Written by hand. |
| `examples/aqua_planet.json` | A star system with an extra ocean planet and moon, built by `examples/define_planet.ps1`. |
| `examples/day_night_timelapse.json` | Only a global script; load it on top of another scene. |

![scenes/vertical_slice.json](images/camp.jpg)

## The modern world

| | |
| --- | --- |
| ![The main avenue of Port Meridian](images/modern/downtown.jpg) | ![Port Meridian between the plain and the snow mountain, with the railway and the road to its station](images/modern/capital.jpg) |
| ![The station of Cedar Bay between the forest and the beach](images/modern/coast_station.jpg) | ![Red Mesa at the edge of the desert](images/modern/red_mesa.jpg) |

`scenes/modern_world.json` is a list of 13 planning calls, not thousands of entities, so building it takes many minutes.
Do that once and keep the result: start the engine with the scene, wait until the last place stands, then save it with
`save scenes/modern_world_built.json` on the console. The launchers open that file when it is there and the list when it is
not. Make the file again after a change to the scene or to how towns and roads are planned.

To add a place, put a `plan_city` or `plan_settlement` call before `plan_highways`: highways join whatever
stands when they are planned; name the place in `plan_railways` to give it a station. The test `modern_world_has_room_for_its_towns` checks that every place has dry, level ground and lies more than 3 km from the next.
