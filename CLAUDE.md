# Working in Autbot Engine (for AI agents)

You control a running game engine through MCP tools (`autbot mcp`) or JSON-RPC
(`POST http://127.0.0.1:7777/rpc {"method": ..., "params": {...}}`). The tool names
below are the MCP names, and the RPC method name is in brackets where it differs.

## First steps
1. `describe_engine` [describe]: conventions, every method, settings, species and scripting API.
2. `get_state`: where the player is, FPS, and streaming status.
3. `screenshot` to look around. Pass `x`, `z` (and optionally `y`) plus `yaw`/`pitch` or `look_at`
   to place the camera. It waits for streaming to finish and returns the image.

## Conventions
- Units are metres. +Y is up. The world is centred on (0,0) and spans +/- `world_size`/2 (default 80 km).
- Yaw 0 faces -Z and yaw 90 faces +X. Pitch is positive when looking up.
- The world is procedural. `query_terrain` gives the height, slope, forest density and biome at any point.
  Use it to choose sites before building, for example a flat dry meadow for a village.

## Building things
- **Terrain:** `edit_terrain {kind: "flatten", x, z, radius, height?, falloff?}` flattens and clears
  trees. `raise` lifts or lowers the ground. `clear` removes vegetation only. `undo_terrain` reverts the last edit.
- **Entities:** `spawn_entity {mesh, position, rotation, scale, color, emissive, snap_to_ground, script, tags, data, name}`.
  The mesh can be `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:oak` (or birch/pine/spruce/bush/fern/rock),
  or a path to a `.gltf`/`.glb` file. With `snap_to_ground: true`, `position[1]` is the height above the terrain.
- **Behaviour:** Rhai scripts. An entity's `script` can define `fn init()` and `fn update(dt)`, where `ID` is its id.
  Global scripts are set with `set_script {name, source}`. You can run code once with `run_script`.
  Script errors appear in `console_log`.
- **Settings:** `set_settings {"time_of_day": 18.5, "tree_distance": 5000}` or `{"preset": "ultra"}`.
- **Persistence:** `save_scene {path}` and `load_scene {path}` write and read plain JSON
  (settings, terrain edits, entities, scripts, player). You can also edit that JSON directly.

## Play-testing
- `set_camera {x, z, mode: "walk"}`, then `set_input {forward: 1, run: true}`, then `wait {seconds: 3}`,
  then `get_state` / `screenshot`, then `set_input {}` to stop.
- `command {line}` runs any console command, such as `fly`, `tp 1200 -800`, `time 6.5` or `census 100`.

## Scripting API (Rhai)
    get_pos(id) set_pos(id,x,y,z) move_by(id,dx,dy,dz) get_rot(id) set_rot(id,yaw,pitch,roll)
    set_scale(id,x,y,z) set_color(id,r,g,b) player_pos() distance_to_player(id)
    terrain_height(x,z) time() rand() spawn(mesh,x,y,z) despawn(id) find(name) tagged(tag)
    get_data(id,key) set_data(id,key,value) log(text) cmd(console_command)

Example: a lantern that bobs and spins.

    fn update(dt) {
        let p = get_pos(ID);
        set_pos(ID, p[0], terrain_height(p[0], p[2]) + 2.0 + sin(time() * 2.0) * 0.3, p[2]);
        let r = get_rot(ID);
        set_rot(ID, r[0] + dt * 45.0, 0.0, 0.0);
    }

## Tips
- Screenshots at 1280x720 are a good balance. Use `hud: true` to see FPS and stats.
- Trees stream in around the camera. `census` only counts tiles that are currently loaded.
- Keep entity counts in the low thousands. Vegetation is the instanced path that scales to millions.
