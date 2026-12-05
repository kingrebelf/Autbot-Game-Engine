# Working in Autbot Engine (for AI agents)

This file is the short briefing. `CLAUDE.md` is an identical copy. The complete reference, with
parameters, return values and examples for every method, is [docs/AGENT_API.md](docs/AGENT_API.md).

You control a running game engine through MCP tools (`autbot mcp`) or JSON-RPC
(`POST http://127.0.0.1:7777/rpc` with `{"method": ..., "params": {...}}`). The names below are the
MCP tool names; the RPC method name is in brackets where it differs. A person may be playing in the
same engine while you work: you share one world and one camera.

## First steps
1. `describe_engine` [describe]: conventions, every method, settings, species and the scripting API.
2. `get_state`: where the player is, FPS, streaming status.
3. `screenshot` to look. Pass `x`, `z` (and optionally `y`) plus `yaw`/`pitch` or `look_at`
   to place the camera first. It waits for streaming to finish and returns the image.

## Conventions
- Units are metres. The world is a star system of spherical planets and moons (`list_bodies`); the home planet has a
  320 km radius. Positions are in the local frame of the body's spawn site: x east, z south (both along the surface),
  y = height above the body's datum radius. Near the site it behaves like a flat world with +Y up.
  Planet-wide placement uses `body`, `lat`, `lon` (degrees) and `alt` (metres above the ground), for example
  `screenshot {lat: 0, lon: 0, alt: 2000000, pitch: -89}` for a view from orbit.
- Yaw 0 faces -Z, yaw 90 faces +X. Pitch is positive when looking up. Angles are degrees.
- Time of day is in hours, 0 to 24. Sunrise is 6, noon 12, sunset 18.
- The world is procedural. `query_terrain` gives height, slope, forest density and biome at any point.
  Use it to choose a site before building, for example a flat dry meadow for a village.

<!-- UPDATE-AFTER-MERGE: the planet branch replaces the flat world with a sphere and f64 coordinates.
     Re-write Conventions (coordinates, "up", gravity, body/planet addressing) in this file, CLAUDE.md
     and docs/AGENT_API.md, and re-check every example position. -->

## Building things
- **Terrain:** `edit_terrain {kind: "flatten", x, z, radius, height?, falloff?}` flattens and clears
  vegetation. `raise` lifts (or with a negative height lowers) the ground. `clear` removes vegetation
  only. `undo_terrain` removes the most recent edit. Keep a scene below 128 edits: the renderer only draws the first 128.
- **Entities:** `spawn_entity` [spawn] `{mesh, position, rotation, scale, color, emissive, snap_to_ground, script, tags, data, name, collider}`.
  `mesh` is `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:oak` (or birch/pine/spruce/bush/fern/rock),
  or a path to a `.gltf`/`.glb` file relative to the engine's working directory. With
  `snap_to_ground: true`, `position[1]` is the height above the terrain. Primitives are 1 m across and
  centred on their origin, so a cube resting on the ground has `position[1] = scale[1] / 2`.
- **Behaviour:** Rhai scripts. An entity's `script` can define `fn init()` and `fn update(dt)`; the constant `ID`
  is its id. Global scripts are installed with `set_script {name, source}`. Run code once with `run_script`.
  Script errors appear in `console_log`.
- **Settings:** `set_settings {"time_of_day": 18.5, "tree_distance": 5000}` or `{"preset": "ultra"}`.
- **Persistence:** `save_scene {path}` and `load_scene {path}` write and read plain JSON
  (settings, terrain edits, entities, scripts, player). You can also edit that JSON directly.

## Play-testing
- `set_camera {x, z, mode: "walk"}`, then `set_input {forward: 1, run: true}`, then `wait {seconds: 3}`,
  then `get_state` / `screenshot`, then `set_input {}` to stop. `set_input` stays in force until you change it.
- `command {line}` runs any console command, such as `fly`, `tp 1200 -800`, `time 6.5` or `census 100`.
- A complete scripted play-test is in `examples/agent_playtest.ps1`.

## Scripting API (Rhai)
    get_pos(id) set_pos(id,x,y,z) move_by(id,dx,dy,dz) get_rot(id) set_rot(id,yaw,pitch,roll)
    set_scale(id,x,y,z) set_color(id,r,g,b) player_pos() distance_to_player(id)
    terrain_height(x,z) time() rand() despawn(id) find(name) tagged(tag)
    get_data(id,key) set_data(id,key,value) log(text) cmd(console_command)

Example: a lantern that bobs and spins.

    fn update(dt) {
        let p = get_pos(ID);
        set_pos(ID, p[0], terrain_height(p[0], p[2]) + 2.0 + sin(time() * 2.0) * 0.3, p[2]);
        let r = get_rot(ID);
        set_rot(ID, r[0] + dt * 45.0, 0.0, 0.0);
    }

Details and more examples: [docs/SCRIPTING.md](docs/SCRIPTING.md).

## Things that will trip you up
- **Numbers in scripts must be floats** where a coordinate, angle or colour is expected: `set_pos(ID, 3.0, 0.0, 4.0)`,
  not `set_pos(ID, 3, 0, 4)`. Ids are integers.
- **`spawn(...)` cannot be called from a script.** `spawn` is a reserved word in Rhai, so the script fails to
  compile. Use `cmd("spawn cube 10 60 20")` instead (it runs after the scripts, and returns no id).
- **A scene's `settings` replace everything**, including the quality preset and `--time`. Send `set_settings`
  after `load_scene` if you need specific values. A partial `settings` object resets the fields it leaves out.
- **`terrain_edits` in a scene file need every field**, including `"_pad0": 0, "_pad1": 0`.
- **`save_scene` does not create folders.** The target directory must exist. `screenshot` does create them.
- **`delete_entity` on an unknown id succeeds** with the text `no entity <id>`.
- **Every `cmd()` and `command` prints its result to the console.** Do not call `cmd()` every frame.
- **`admin off` only limits console commands** (`fly`, `noclip`, `tp`, `up`, `speed`, `flatten`, `raise`, `clear`).
  API methods such as `set_camera` and `edit_terrain` are not restricted.

<!-- UPDATE-AFTER-MERGE: the audit branch may fix several items in this list (script spawn, scene
     settings order, required _pad fields, save_scene folders) and adds new tools. Re-test each
     line against the merged build and delete the ones that no longer apply. -->

## Tips
- Screenshots at 1280x720 are a good balance. Use `hud: true` to see FPS and statistics.
- Trees stream in around the camera. `census` only counts tiles that are currently loaded.
- Keep entity counts in the low thousands (at most 4096 are drawn). Vegetation is the instanced path that
  scales to millions; `tree:*` entities use it too (at most 1024 of them).
- After moving the camera a long way, the view needs a moment to stream in. `screenshot` waits for you;
  `get_state` shows `streaming.pending_tiles`.
