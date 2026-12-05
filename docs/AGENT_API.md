# Agent API reference

Everything an agent, script or external tool can do to a running engine.
For a short orientation read [AGENTS.md](../AGENTS.md) first.

This reference was written against the engine's own `describe` output and the MCP `tools/list` reply of
version 0.1.0, and every example below was run against that build. The engine is the source of truth:

    autbot.exe call describe

<!-- UPDATE-AFTER-MERGE: the audit branch adds many agent tools and the planet branch adds
     universe/body/procgen methods and changes coordinates. Regenerate the method list from
     `autbot.exe call describe` and the MCP `tools/list` reply of the merged build, add a section for
     every new method, and re-run every example. Check the 25-method count in "Method index". -->

## Contents

- [Two transports](#two-transports)
- [Conventions](#conventions)
- [Method index](#method-index)
- [Methods](#methods)
- [Worked example: build and test a small site](#worked-example-build-and-test-a-small-site)
- [Limits and known quirks](#limits-and-known-quirks)

## Two transports

### JSON-RPC over HTTP

The engine listens on `127.0.0.1` only (not reachable from other machines), port 7777 unless `--port` is given.

    POST http://127.0.0.1:7777/rpc
    {"method": "get_state", "params": {}}

Reply, always HTTP 200 with a JSON body:

    {"ok": true, "result": ...}
    {"ok": false, "error": "message"}

- `params` may be omitted; it defaults to `{}`.
- This is a simple JSON protocol, not JSON-RPC 2.0: there is no `id` or `jsonrpc` field and no batching.
- `GET` or `POST` to `/health` returns `{"ok": true}` when the engine is up.
- There is no authentication. Any local program can call the API.
- Requests are executed on the engine's main thread between frames, one at a time, so each call sees a consistent
  world. A call waits up to 600 seconds for its result.

From a shell, `autbot.exe call <method> [json] [--port N]` sends one request and prints the result
(exit code 1 and `error: ...` on failure). See [GETTING_STARTED.md](GETTING_STARTED.md#examples) for shell quoting.

    curl -s http://127.0.0.1:7777/rpc -d '{"method":"query_terrain","params":{"x":0,"z":0}}'

### MCP over stdio

`autbot.exe mcp` is a Model Context Protocol server. It reads newline-delimited JSON-RPC 2.0 messages on stdin and
answers on stdout. It is a thin bridge: each tool call is forwarded to the HTTP API of an engine on the same port.

- If no engine answers on the port, the bridge starts one (`autbot.exe --port N`, or `autbot.exe headless --port N`
  when `--headless` was given) and waits up to 60 seconds for it. The engine it starts keeps running after the MCP
  client disconnects.
- Supported requests: `initialize`, `ping`, `tools/list`, `tools/call`. There are no resources or prompts.
- A tool result is one text item containing the pretty-printed JSON result. `screenshot` adds an image item
  (PNG, base64). Errors come back as a result with `"isError": true` and the error text.
- Tool names match the method names except `describe_engine` (method `describe`) and `spawn_entity` (method `spawn`).

Client configuration is in the [README](../README.md#connecting-an-ai-agent).

## Conventions

| Topic | Rule |
| --- | --- |
| Units | Metres, seconds, degrees. Time of day in hours (0 to 24). |
| Axes | +Y is up. The ground plane is X (east) and Z (south). |
| World extent | A spherical planet (default radius 320 km) in a star system. x and z are measured along the surface from the body's spawn site, y is the height above the datum radius. Use `body`, `lat`, `lon`, `alt` to go anywhere; `list_bodies` lists the planets and moons. |
| Yaw | 0 looks along -Z (north), 90 along +X (east). |
| Pitch | Positive looks up. The player's pitch is limited to about +/-89 degrees for mouse input. |
| Player position | The feet. The eye is 1.72 m higher. |
| Entity rotation | `[yaw, pitch, roll]` in degrees: yaw about Y, then pitch about X, then roll about Z. Yaw turns the entity's local +Z axis towards (sin yaw, cos yaw) in x, z. |
| Colours | `[r, g, b]`, each 0 to 1, linear. |
| Numbers | Any JSON number. Positions are stored as 32-bit floats, so values you read back differ slightly from what you sent (0.3 comes back as 0.30000001192092896). |
| Ids | Positive integers, unique per entity, assigned by the engine. |

## Method index

25 methods. MCP tool name first, RPC method in brackets where it differs.

| Group | Methods |
| --- | --- |
| Discover | [`describe_engine`](#describe_engine-describe) [describe], [`get_state`](#get_state), [`console_log`](#console_log) |
| See | [`screenshot`](#screenshot) |
| Move and play | [`set_camera`](#set_camera), [`set_input`](#set_input), [`wait`](#wait), [`command`](#command) |
| Terrain | [`query_terrain`](#query_terrain), [`edit_terrain`](#edit_terrain), [`undo_terrain`](#undo_terrain), [`census`](#census) |
| Entities | [`spawn_entity`](#spawn_entity-spawn) [spawn], [`update_entity`](#update_entity), [`delete_entity`](#delete_entity), [`get_entity`](#get_entity), [`list_entities`](#list_entities) |
| Scripts | [`run_script`](#run_script), [`set_script`](#set_script) |
| Settings | [`get_settings`](#get_settings), [`set_settings`](#set_settings) |
| Scenes | [`save_scene`](#save_scene), [`load_scene`](#load_scene), [`get_scene`](#get_scene) |

The RPC method `teleport` is an alias of `set_camera`. It is not exposed as an MCP tool.

## Methods

Each entry lists parameters (all optional unless marked required), the result, and an example that was run
against the engine. Examples use the `autbot.exe call` form in Git Bash quoting; the JSON is what matters.

---

### `describe_engine` [describe]

Returns an overview of the engine. Call it first.

Parameters: none.

Result: an object with

| Field | Content |
| --- | --- |
| `engine`, `version` | `"Autbot Engine"`, `"0.1.0"` |
| `summary`, `coordinates` | Short descriptions in text. |
| `methods` | Text: one line per API method with its parameters. |
| `console_commands` | Text: the output of the `help` command. |
| `settings` | The current settings (same as `get_settings`). |
| `species` | `["oak", "birch", "pine", "spruce", "bush", "fern", "rock"]` |
| `primitives` | The mesh names accepted by `spawn`. |
| `scripting` | Text: the scripting API summary. |
| `state` | The same object as `get_state`. |

    autbot.exe call describe

---

### `get_state`

Parameters: none.

Result:

```json
{
  "player": {
    "position": [0.0, 89.9, 0.0],
    "eye": [0.0, 91.62, 0.0],
    "yaw_deg": 0.0,
    "pitch_deg": -2.86,
    "mode": "walk",
    "on_ground": true,
    "velocity": [0.0, 0.0, 0.0]
  },
  "ground_height": 89.9,
  "forest_density_here": 1.0,
  "time_of_day": 9.5,
  "sim_time": 15.86,
  "fps": 26.8,
  "frame_ms": 37.3,
  "gpu": "NVIDIA GeForce RTX 4090 (Vulkan)",
  "resolution": [1280, 720],
  "streaming": { "resident_tiles": 1896, "pending_tiles": 0, "instances": 746223 },
  "render": { "draw_calls": 107, "terrain_nodes": 403, "resident_tiles": 0, "resident_instances": 0 },
  "entities": 0,
  "terrain_edits": 0,
  "admin": true
}
```

Notes:

- `mode` is `walk`, `fly` or `noclip`.
- `sim_time` is seconds of simulated time since the engine started.
- `streaming.pending_tiles` is the number of vegetation tiles still being generated. Zero means the view is complete.
- In headless mode `fps` is the rate of the idle simulation loop (about 60 at most), not a rendering speed, and
  `render` holds the numbers of the last screenshot (zeros before the first one). Use `bench` to measure
  performance. `render.resident_tiles` and `render.resident_instances` are only filled in window mode; use `streaming` instead.

---

### `console_log`

Returns recent console output, including script `log()` lines and script errors.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `lines` | integer | 40 | How many of the most recent lines to return. The engine keeps about 400. |

Result: an array of strings, oldest first.

    autbot.exe call console_log '{"lines":5}'
    [ "Autbot Engine 0.1.0 on NVIDIA GeForce RTX 4090 (Vulkan)", "Press ` (backtick) for the console, type 'help' for commands.", "[script] hi" ]

---

### `screenshot`

Optionally moves the camera, waits for streaming, renders one frame to a PNG file and returns its path.
Over MCP the image itself is also returned.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `x`, `z` | number | keep position | Camera position. `z` is required when `x` is given. |
| `y` | number | ground + 1.7 | Height of the **eye** (absolute, not above ground). Giving `y` while in walk mode switches to fly mode. |
| `yaw`, `pitch` | number | keep | View direction in degrees. |
| `look_at` | `[x, y, z]` | | Point the camera at a world position. Applied after `yaw`/`pitch`. |
| `time_of_day` | number | keep | Sets the time of day (and leaves it set). |
| `width`, `height` | integer | 1280, 720 | Image size, limited to 64 to 7680 by 64 to 4320. |
| `hud` | boolean | false | Draw the HUD into the image. |
| `settle` | boolean | true | Wait until all vegetation tiles around the camera are loaded. |
| `settle_seconds` | number | 20 | Upper limit for that wait. |
| `path` | string | `screenshots/shot_<n>.png` | Output file. Missing folders are created. Relative paths are relative to the engine's working directory. |

Result:

```json
{
  "path": "\\\\?\\C:\\game\\screenshots\\t1.png",
  "width": 640,
  "height": 360,
  "camera": { "eye": [0.0, 91.6, 0.0], "yaw_deg": 30.0, "pitch_deg": -8.0 }
}
```

    autbot.exe call screenshot '{"x":0,"z":0,"yaw":30,"pitch":-8,"width":640,"height":360,"path":"screenshots/t1.png"}'

Notes:

- The camera move is permanent: the player stays where the screenshot put them. In a shared session this moves the
  person who is playing.
- On Windows the returned `path` is an extended-length path that starts with `\\?\`. Most programs accept it as is.
- The picture adapts its exposure over a second or two after a large move (for example from open sky into deep
  forest). If brightness matters, call `set_camera`, then `wait {"seconds": 3}`, then `screenshot` without a position.
- The simulation does not advance while a screenshot settles and renders.

---

### `set_camera`

Moves the player. Alias: `teleport` (RPC only).

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `x`, `z` | number | keep | Position. |
| `y` | number | ground height | Height of the **feet** (absolute). Note the difference from `screenshot`, where `y` is the eye. |
| `yaw`, `pitch` | number | keep | View direction in degrees. |
| `look_at` | `[x, y, z]` | | Point the camera at a world position. |
| `mode` | `"walk"`, `"fly"`, `"noclip"` | keep | Movement mode. |

Velocity is reset to zero. Result: the `player` object of `get_state`.

    autbot.exe call set_camera '{"x":10,"z":-20,"yaw":150,"pitch":0,"mode":"walk"}'
    { "position": [10.0, 85.35, -20.0], "eye": [10.0, 87.07, -20.0], "yaw_deg": 150.0, "pitch_deg": 0.0, "mode": "walk", "on_ground": true, "velocity": [0.0, 0.0, 0.0] }

In walk mode a player placed above the ground falls; placed below it, the player is lifted back to the surface.

---

### `set_input`

Holds movement input, as if keys were held down. The input stays in force until the next `set_input`.
Every call replaces all five values; fields you leave out are reset.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `forward` | number, -1 to 1 | 0 | Forward (W) or back (S). |
| `right` | number, -1 to 1 | 0 | Right (D) or left (A). |
| `up` | number, -1 to 1 | 0 | Up or down in fly and noclip modes. |
| `run` | boolean | false | Run on foot; 6x speed when flying. |
| `jump` | boolean | false | Jump whenever the player is on the ground. |

Result: `{"ok": true}`.

    autbot.exe call set_input '{"forward":1,"run":true}'
    autbot.exe call wait '{"seconds":3}'
    autbot.exe call set_input '{}'

In window mode the keyboard state overwrites this input every frame, so `set_input` is only reliable in headless
mode. In a window, use `set_camera` to move the player instead.

---

### `wait`

Lets the simulation run, then replies. Scripts, physics, the day cycle and streaming continue meanwhile.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `seconds` | number | 1 | Simulated seconds to wait. |

Result: `{"waited": 3.0}`.

Simulated time advances by at most 0.1 s per frame, so on a very slow machine a wait can take longer in real time.
Other calls sent while a `wait` is pending are still answered.

---

### `command`

Runs one console command. This gives agents every command a player has; see [PLAYING.md](PLAYING.md#command-reference).

| Parameter | Type | Meaning |
| --- | --- | --- |
| `line` (required) | string | The command line, for example `tp 1200 -800`. |

Result: the command's output as a string (possibly empty). An unknown command or a bad argument is an error.

    autbot.exe call command '{"line":"census 50"}'
    "within 50 m: oak 427, birch 0, pine 0, spruce 0, bush 320, fern 904, rock 22"

    autbot.exe call command '{"line":"quit"}'
    "bye"

`quit` is the way to stop the engine over the API.

---

### `query_terrain`

Reads the procedural world at one or more points. This does not need the area to be loaded or visible.

| Parameter | Type | Meaning |
| --- | --- | --- |
| `x`, `z` | number | One point. |
| `points` | `[[x, z], ...]` | Many points in one call. Use this for surveys; thousands of points are fine. |

Give either `x` and `z`, or `points`. Result: always an array, one object per point:

```json
[
  {
    "x": 200.0,
    "z": 300.0,
    "height": 50.77,
    "slope_deg": 3.5,
    "forest_density": 1.0,
    "biome": "broadleaf forest",
    "underwater": false
  }
]
```

| Field | Meaning |
| --- | --- |
| `height` | Ground height in metres, including terrain edits. |
| `slope_deg` | Steepness: 0 is flat. Walking is blocked above about 52. |
| `forest_density` | 0 to 1. Roughly the chance that a tree stands in each 4.2 m cell. |
| `biome` | `water`, `alpine` (above 1300 m), `conifer forest`, `broadleaf forest` (density above 0.4) or `meadow`. |
| `underwater` | True when the ground is below `water_level`. |

    autbot.exe call query_terrain '{"points":[[0,0],[200,300]]}'

Note: `forest_density` describes the natural world. It does not drop to zero where a `flatten` or `clear` edit
removed the vegetation.

---

### `edit_terrain`

Adds a circular terrain edit ("stamp"). Edits are kept in a list, saved with the scene, and applied in order.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `kind` | `"flatten"`, `"raise"`, `"clear"` | `"flatten"` | See below. |
| `x`, `z` (required) | number | | Centre. |
| `radius` | number | 20 | Radius of the full-strength area in metres. |
| `falloff` | number | radius / 2 | Width of the ring outside the radius where the edit blends into the natural terrain. |
| `height` | number | flatten: ground height at the centre; otherwise 0 | Flatten: the target height. Raise: metres to add (negative digs). |

| Kind | Ground | Vegetation |
| --- | --- | --- |
| `flatten` | Set to `height` inside the radius, blended across the falloff ring. | Removed inside the radius plus half the falloff. |
| `raise` | Raised by `height` inside the radius, blended across the falloff ring. | Kept (it moves with the ground). |
| `clear` | Unchanged. | Removed inside the radius. |

Result: `{"edits": 1}` (the number of edits now in the list).

    autbot.exe call edit_terrain '{"kind":"flatten","x":920,"z":20,"radius":42,"falloff":18}'

Each edit regenerates the vegetation around the camera, which takes a moment. Keep the total below 128 edits:
physics applies all of them but the renderer only the first 128.

---

### `undo_terrain`

Removes the most recent terrain edit. Parameters: none. Result: the string `"removed last terrain edit"`
(also when the list was already empty).

---

### `census`

Counts loaded vegetation by species around a point.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `x`, `z` | number | player position | Centre. |
| `radius` | number | 100 | Radius in metres. |

Result:

```json
{
  "radius": 100.0,
  "counts": { "oak": 1706, "birch": 0, "pine": 0, "spruce": 0, "bush": 1232, "fern": 3706, "rock": 81 },
  "note": "only tiles currently streamed in are counted"
}
```

Only vegetation near the camera is loaded: trees within `tree_distance`, ground cover (bush, fern, rock) within
`ground_distance`. To count somewhere else, move the camera there first and wait for streaming. Entities with a
`tree:` mesh are not counted.

---

### `spawn_entity` [spawn]

Creates an entity.

| Parameter | Type | Default | Meaning |
| --- | --- | --- | --- |
| `mesh` | string | `"cube"` | `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:<species>`, or a `.gltf` / `.glb` path. |
| `name` | string | `<mesh>_<id>` | Any label. Names need not be unique. |
| `position` | `[x, y, z]` | 6 m in front of the player, on the ground | World position. |
| `snap_to_ground` | boolean | false | When true, `position[1]` is a height above the terrain at x, z instead of an absolute height. |
| `rotation` | `[yaw, pitch, roll]` | `[0, 0, 0]` | Degrees. |
| `scale` | `[x, y, z]` | `[1, 1, 1]` | Primitives are 1 m across, centred on their origin. |
| `color` | `[r, g, b]` | `[0.8, 0.8, 0.8]` | Multiplied with the mesh's own colours. |
| `emissive` | number | 0 | Adds `color x emissive` to the lit result; values of 3 to 6 make a visible glow. It does not light other objects. |
| `collider` | boolean | true | Blocks the walking player (see below). |
| `script` | string | `""` | Rhai source. See [SCRIPTING.md](SCRIPTING.md). |
| `tags` | array of strings | `[]` | For `list_entities {tag}` and the script function `tagged`. |
| `data` | any JSON | `null` | Your own data. Scripts read and write it with `get_data` / `set_data`. |

Result: `{"id": 1}`.

    autbot.exe call spawn '{"mesh":"cube","position":[12,0.5,-22],"snap_to_ground":true,"name":"box","tags":["t"],"data":{"hp":5}}'

Notes:

- **Primitives.** `cube`: 1 x 1 x 1. `sphere`: diameter 1. `cylinder` and `cone`: diameter 1, height 1, axis along Y.
  `plane`: 1 x 1, flat, facing up. All are centred on the origin, so with `snap_to_ground` a cube of height `h` rests on the
  ground at `position[1] = h / 2`.
- **`tree:` meshes** are drawn through the vegetation renderer with the correct level of detail. They use
  `position`, the yaw part of `rotation`, and `scale[1]` as a uniform scale (0 to 4). `color` and `emissive` are ignored.
  Their origin is at the base, so `position[1] = 0` with `snap_to_ground`. At most 1024 are drawn. Species: oak, birch,
  pine, spruce, bush, fern, rock.
- **glTF files** are loaded on first use; the path is relative to the engine's working directory. All meshes in the
  file are merged into one. Positions, normals, vertex colours and the material base colour are used; textures,
  skins and animations are ignored, and only each node's own transform is applied (parent transforms are not).
  A failed load is reported once in the console log and the entity is not drawn.
- **Colliders** are simple: a vertical cylinder around the entity's position with a radius of half the largest
  scale component. Long thin shapes such as walls block a larger circle than they look. Set `collider: false` for
  decoration.
- At most 4096 non-tree entities are drawn.

---

### `update_entity`

Changes fields of an existing entity.

| Parameter | Type | Meaning |
| --- | --- | --- |
| `id` (required) | integer | The entity. |
| any `spawn` field | | New value for that field. Fields you leave out keep their value. |

Result: `{"id": 1}`. An unknown id is an error (`no entity 99`). Sending `script` restarts the script: its `init()` runs again.

    autbot.exe call update_entity '{"id":1,"color":[1,0,0],"scale":[2,2,2]}'

---

### `delete_entity`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `id` (required) | integer | The entity. |

Result: the string `"deleted 1"`, or `"no entity 99"` when there is no such entity (this is not reported as an error).

---

### `get_entity`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `id` (required) | integer | The entity. |

Result: the full entity, in the same form as in a scene file. An unknown id is an error.

```json
{
  "id": 1, "name": "box", "mesh": "cube",
  "position": [12.0, 0.5, -22.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0],
  "color": [0.8, 0.8, 0.8], "emissive": 0.0,
  "snap_to_ground": true, "collider": true,
  "script": "", "tags": ["t"], "data": { "hp": 5 }
}
```

`position` is returned as stored. For a `snap_to_ground` entity `position[1]` is still the height above ground;
add `query_terrain` to get its absolute height.

---

### `list_entities`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `tag` | string | Only entities that have this tag. |

Result: an array of summaries.

```json
[ { "id": 1, "name": "box", "mesh": "cube", "position": [12.0, 0.5, -22.0], "tags": ["t"], "has_script": false } ]
```

---

### `run_script`

Evaluates Rhai code once and returns the value of the last expression.

| Parameter | Type | Meaning |
| --- | --- | --- |
| `source` (required) | string | Rhai code. |

Result: a string containing the value encoded as JSON. Numbers, booleans, strings and arrays are returned;
anything else (including "no value" and object maps) comes back as `"null"`. A compile or runtime error is an error.
`ID` is -1 here.

    autbot.exe call run_script '{"source":"let p = player_pos(); p[0] + 1.0"}'
    "11.0"
    autbot.exe call run_script '{"source":"tagged(\"lantern\").len()"}'
    "6"

---

### `set_script`

Installs, replaces or removes a named global script. A global script may define `fn init()` (runs once) and
`fn update(dt)` (runs every frame). Global scripts are saved with the scene.

| Parameter | Type | Meaning |
| --- | --- | --- |
| `name` (required) | string | Script name. Installing under an existing name replaces that script and runs `init()` again. |
| `source` (required) | string | Rhai source. An empty string removes the script. |

Result: `{"scripts": ["clock"]}` (the names now installed).

    autbot.exe call set_script '{"name":"clock","source":"fn init() { log(\"hi\"); }"}'

The call succeeds even if the script does not compile; the error then appears in `console_log`. Check it after installing.

---

### `get_settings`

Parameters: none. Result: all settings as one object. See [SETTINGS.md](SETTINGS.md).

---

### `set_settings`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `preset` | `"low"`, `"medium"`, `"high"`, `"ultra"` | Applied first. An unknown preset name is ignored. |
| any setting name | its type | Applied after the preset, so you can combine both. |

Result: all settings after the change. An unknown setting name or a value of the wrong type is an error.

    autbot.exe call set_settings '{"preset":"low","time_of_day":18}'

If one key in a call is rejected, keys processed before it (and the preset) have already been changed but are not
fully applied to the renderer. Send a corrected call to bring everything in line.

---

### `save_scene`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `path` (required) | string | File to write. The folder must already exist. |

Result: `{"path": "my_scene.json"}`. The format is described in [SCENES.md](SCENES.md).

---

### `load_scene`

| Parameter | Type | Meaning |
| --- | --- | --- |
| `path` | string | Scene file to read. |
| `scene` | object | Or a scene given inline. |

One of the two is required. Result: `{"entities": 40}` (the entity count after loading).

Each top-level key replaces that part of the world; keys that are absent leave it alone. So
`{"scene": {"entities": []}}` deletes all entities and nothing else, and
`{"scene": {"entities": [], "terrain_edits": [], "scripts": []}}` gives an empty world with the current settings.
A `settings` key replaces all settings, including the quality preset.

---

### `get_scene`

Parameters: none. Result: the whole scene as JSON, exactly what `save_scene` would write.

---

## Worked example: build and test a small site

The same sequence works as MCP tool calls. Lines starting with `#` are comments.

    # 1. Find out where we are and what the engine offers
    autbot.exe call describe
    autbot.exe call get_state

    # 2. Survey: a grid of points around a candidate site
    autbot.exe call query_terrain '{"points":[[900,0],[920,20],[940,40]]}'
    #    -> pick a point with biome "meadow", low slope_deg and underwater false

    # 3. Prepare the ground
    autbot.exe call edit_terrain '{"kind":"flatten","x":920,"z":20,"radius":30,"falloff":15}'

    # 4. Build: a hut and a glowing lamp that flickers
    autbot.exe call spawn '{"name":"hut","mesh":"cube","position":[920,1.5,20],"scale":[6,3,5],"color":[0.6,0.5,0.4],"snap_to_ground":true}'
    autbot.exe call spawn '{"name":"roof","mesh":"cone","position":[920,4.0,20],"scale":[9,2,9],"color":[0.4,0.15,0.1],"snap_to_ground":true,"collider":false}'
    autbot.exe call spawn '{"name":"lamp","mesh":"sphere","position":[925,2.5,24],"scale":[0.4,0.4,0.4],"color":[1,0.6,0.2],"emissive":5,"snap_to_ground":true,"collider":false,"tags":["lantern"],"script":"fn update(dt) { let f = 0.5 + 0.5 * sin(time() * 9.0); set_color(ID, 1.0, 0.55 + 0.15 * f, 0.22); }"}'

    # 5. Look at it from outside, in evening light
    autbot.exe call screenshot '{"x":935,"z":45,"y":66,"look_at":[920,60,20],"time_of_day":17.5}'

    # 6. Walk up to it like a player and check nothing went wrong
    autbot.exe call set_camera '{"x":920,"z":50,"yaw":0,"mode":"walk"}'
    autbot.exe call set_input '{"forward":1}'
    autbot.exe call wait '{"seconds":4}'
    autbot.exe call set_input '{}'
    autbot.exe call get_state
    autbot.exe call console_log '{"lines":20}'

    # 7. Keep it
    autbot.exe call save_scene '{"path":"my_site.json"}'

Complete, runnable versions of this workflow are in [examples/](../examples/README.md):
`build_village.ps1` builds a 40-entity village, and `agent_playtest.ps1` is an automated play-test with pass/fail checks.

![The village built by examples/build_village.ps1](images/village.jpg)

## Limits and known quirks

These describe version 0.1.0 as it behaves, including behaviour that is likely to be fixed.

| Area | Behaviour |
| --- | --- |
| Shared camera | There is one player. `screenshot` and `set_camera` move the person who is playing. |
| Window mode input | Keyboard state overwrites `set_input` every frame. |
| Scene settings | `load_scene` with a `settings` block replaces every setting; a partial block resets the missing fields to their defaults. |
| Terrain edits in scenes | Each edit object needs all eight fields, including `_pad0` and `_pad1` (use 0). |
| Entities in scenes | An entity without an `id` gets id 0. Give every entity a unique positive id when you write scene JSON by hand. |
| Ids after loading | New ids continue from the highest id ever used in the session, even after a scene with fewer entities is loaded. |
| `save_scene` | Does not create folders. |
| `delete_entity` | An unknown id is not an error. |
| `set_script` | A script that fails to compile is still installed; read `console_log`. |
| Script `spawn()` | Cannot be used: `spawn` is a reserved word in Rhai. Use `cmd("spawn ...")`. |
| `msaa` | Changing it at run time has no effect; set it at start. |
| `admin off` | Restricts console commands only (also through `command`), not API methods. |
| Capacity | 4096 drawn entities, 1024 `tree:` entities, 128 terrain edits, 1024 vegetation instances per tile. |
| Security | No authentication; local connections only. `load_scene`, `save_scene` and `screenshot` read or write any path the engine process can access, and scripts can run console commands. Only connect agents you trust. |
