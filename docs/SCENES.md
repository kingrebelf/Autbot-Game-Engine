# Scene files

A scene is one JSON file that holds everything that differs from the bare procedural world:
settings, terrain edits, entities, global scripts and the player's position. The terrain and the forest
themselves are never stored; they are regenerated from the `seed` in the settings.

<!-- UPDATE-AFTER-MERGE: the planet branch adds universe / star system / body data and f64
     positions, and procgen descriptions may be stored in scenes. Re-save scenes/vertical_slice.json
     and the examples with the merged build, diff them against this page, and update the field tables. -->

## Saving and loading

| Action | Console | Agent API | Command line |
| --- | --- | --- | --- |
| Save | `save my_scene.json` | `save_scene {"path": "my_scene.json"}` | |
| Load | `load my_scene.json` | `load_scene {"path": "my_scene.json"}` or `load_scene {"scene": {...}}` | `autbot.exe --scene my_scene.json` |
| Read without saving | | `get_scene {}` | |

Paths are relative to the engine's working directory. Saving does not create folders. Console paths cannot contain spaces.

## Structure

```json
{
  "engine": "autbot",
  "version": "0.1.0",
  "settings": { "seed": 1337, "time_of_day": 8.2, "tree_distance": 2000.0 },
  "terrain_edits": [
    { "x": 30.0, "z": -40.0, "radius": 16.0, "falloff": 10.0, "height": 80.1, "kind": 0.0, "_pad0": 0.0, "_pad1": 0.0 }
  ],
  "entities": [
    {
      "id": 1,
      "name": "cabin_floor",
      "mesh": "cube",
      "position": [30.0, 0.15, -40.0],
      "rotation": [0.0, 0.0, 0.0],
      "scale": [7.0, 0.3, 5.0],
      "color": [0.12, 0.08, 0.05],
      "emissive": 0.0,
      "snap_to_ground": true,
      "collider": true,
      "script": "",
      "tags": [],
      "data": null
    }
  ],
  "scripts": [
    { "name": "day_night_timelapse", "source": "fn init() { cmd(\"timescale 900\"); }" }
  ],
  "player": { "position": [28.0, 80.1, -24.0], "yaw": 7.1, "pitch": 1.0, "mode": "walk" }
}
```

### Loading rules

- **Every top-level key is optional.** A key that is present replaces that part of the world; a key that is absent
  leaves it untouched. A file with only `"scripts"` adds behaviour to whatever is loaded; a file with only
  `"entities": []` deletes all entities.
- `engine` and `version` are written for information and ignored when loading.
- Keys are processed in this order: `settings`, `terrain_edits`, `entities`, `scripts`, `player`.
- If any part fails to parse, loading stops with an error. Parts that were processed before the error stay loaded.

### `settings`

The same object as `get_settings`; every field is listed in [SETTINGS.md](SETTINGS.md).

When present, it **replaces all settings**. Fields you leave out go back to their built-in defaults, not to their
previous values. That includes quality: a scene saved on one machine carries that machine's tree distance and
shadow resolution to every machine that loads it, and overrides `--preset`, `--set` and `--time` on the command line.

If a scene should work with whatever quality the user has chosen, delete the `settings` block, or keep only the
block and re-apply a preset after loading. The scenes in `examples/` have no `settings` block for this reason.

### `terrain_edits`

A list of circular stamps, applied in order. See [`edit_terrain`](AGENT_API.md#edit_terrain) for what they do.

| Field | Meaning |
| --- | --- |
| `x`, `z` | Centre in world metres. |
| `radius` | Radius of the full-strength area. |
| `falloff` | Width of the blend ring outside the radius. |
| `height` | Flatten: target height. Raise: metres added (negative digs). Clear: unused. |
| `kind` | `0` flatten, `1` raise, `2` clear vegetation only. |
| `_pad0`, `_pad1` | Unused, but **required**: write `0`. Without them the file fails to load with ``missing field `_pad0` ``. |

Keep the list under 128 entries. A flatten stamp stores an absolute height, so it only makes sense with the
seed it was made for.

### `entities`

A list of entity objects. The fields are those of [`spawn_entity`](AGENT_API.md#spawn_entity-spawn), plus `id`.

| Field | Default when omitted | Notes |
| --- | --- | --- |
| `id` | 0 | Give every entity a unique positive integer. The engine does not assign ids to loaded entities, and several entities with id 0 cannot be told apart by the API or by scripts. |
| `name` | `""` | Not generated on load. |
| `mesh` | `"cube"` | Primitive, `tree:<species>`, or a glTF path relative to the working directory. |
| `position` | `[0, 0, 0]` | With `snap_to_ground`, `position[1]` is the height above the terrain. |
| `rotation` | `[0, 0, 0]` | Yaw, pitch, roll in degrees. |
| `scale` | `[1, 1, 1]` | |
| `color` | `[0.8, 0.8, 0.8]` | |
| `emissive` | 0 | |
| `snap_to_ground` | false | Recommended for anything that stands on the terrain: the entity then follows the ground if the terrain changes. |
| `collider` | true | |
| `script` | `""` | Rhai source as one JSON string. Newlines inside it are written `\n`. |
| `tags` | `[]` | |
| `data` | `null` | Any JSON. |

Unknown fields are ignored. Loading entities restarts all scripts (their `init()` runs again).

### `scripts`

A list of `{ "name": ..., "source": ... }` objects: the global scripts, as installed with
[`set_script`](AGENT_API.md#set_script). The list replaces all installed global scripts.
See [SCRIPTING.md](SCRIPTING.md).

### `player`

| Field | Meaning |
| --- | --- |
| `position` | `[x, y, z]` of the feet. |
| `yaw`, `pitch` | View direction in degrees. |
| `mode` | `"walk"`, `"fly"` or `"noclip"`. |

Each field is optional. Movement speeds are not saved.

## Writing a scene by hand

The smallest useful scene needs only what you want to change. This one flattens a site and places a glTF model
on it (a shortened version of [`examples/gltf_import.json`](../examples/gltf_import.json)):

```json
{
  "terrain_edits": [
    { "x": 920, "z": 20, "radius": 34, "falloff": 16, "height": 58.1, "kind": 0, "_pad0": 0, "_pad1": 0 }
  ],
  "entities": [
    {
      "id": 1,
      "name": "cottage_a",
      "mesh": "examples/assets/cottage.gltf",
      "position": [908, 0, 12],
      "rotation": [35, 0, 0],
      "snap_to_ground": true
    }
  ],
  "player": { "position": [918, 58.1, 52], "yaw": 5, "pitch": 3, "mode": "walk" }
}
```

![examples/gltf_import.json](images/gltf_import.jpg)

Checklist for hand-written scenes:

1. Get heights from `query_terrain` rather than guessing, or use `snap_to_ground`.
2. Unique positive `id` on every entity.
3. `_pad0` and `_pad1` on every terrain edit.
4. No `settings` block unless you mean to replace all settings.
5. Load it and read the console log (`console_log`) for mesh or script errors.

## Scenes in this repository

| File | Content |
| --- | --- |
| `scenes/vertical_slice.json` | A cabin, a watchtower, a bobbing lantern and a planted oak in a flattened forest clearing. Includes a full `settings` block (medium-level distances, 08:12). |
| `examples/village_meadow.json` | Six cottages, a well and flickering lanterns on a flattened lakeside meadow; 40 entities, built by `examples/build_village.ps1`. |
| `examples/gltf_import.json` | Three instances of a generated glTF cottage and a planted oak. |
| `examples/day_night_timelapse.json` | Only a global script; load it on top of another scene. |

![scenes/vertical_slice.json](images/camp.jpg)
