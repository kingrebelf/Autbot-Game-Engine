# Hardening review (agent API, settings, scenes, launch)

Scope: the whole codebase was read. Fixes were made in `main.rs`, `api.rs`, `mcp.rs`,
`script.rs`, `scene.rs`, `settings.rs`, the HUD/console code in `engine.rs`, and the new
`tools.rs`, `agent.rs` and `ui.rs`. Rendering, terrain, vegetation and player code belong to
other workstreams, so problems there are listed under "Open" and were not changed.

How it was checked: 81 unit tests, 7 integration tests that drive the binary (2 need a GPU),
and `tests/agent_smoke.py`, which calls all 46 tools with valid and invalid arguments over
HTTP and over MCP stdio (about 190 calls per transport, 0 failures).

## Fixed

### Agent API (HTTP JSON-RPC)
| Problem | Fix |
|---|---|
| Any web page open in a browser could POST to the API (no Origin or Host check) and make the engine write files through `save_scene` or `screenshot`. | Requests with a foreign `Origin` or `Host` get 403. The server still binds to 127.0.0.1 only. |
| No limit on request size; one thread per request with no cap. | 16 MiB body limit (413), at most 64 requests in flight (503). |
| `save_scene` and `screenshot` wrote to any path with any extension, including UNC paths (`\\host\share`), which also leak credentials on Windows. | `agent::check_path`: no UNC, no NUL, scenes must be `.json`, images `.png`/`.jpg`. Mesh paths are checked the same way. |
| Arguments were not validated. Wrong types were silently ignored, unknown keys dropped, huge values accepted. | Every tool declares its parameters in `tools.rs`; types, ranges, enums, required and unknown keys are checked, with "did you mean" hints. Numbers beyond +/-1e9 are refused (they became infinity as f32 and put NaN in the camera). |
| Errors had no codes; a parse error and a failed tool looked the same. | JSON-RPC codes: -32700, -32600, -32601, -32602, -32000 (tool failed), -32001 (engine busy or stopping). JSON-RPC 2.0 envelope and batches are supported; the old `{ok, result}` envelope still works. |
| `set_settings` applied half of a request before failing on a bad key. | Applied to a copy; nothing changes unless every key is valid. |
| `delete_entity` reported success for an id that did not exist. | Returns an error. |
| `spawn_entity` with a mesh that does not exist created an invisible entity. | The mesh is loaded first; the error says why it failed. |
| `set_script` accepted a script that does not compile, which then failed every frame. | Compiled first; the compile error is returned. |
| `query_terrain` accepted any number of points. | 10,000 per call. |
| The API was not served while the window was minimised, so agent calls hung. | The engine keeps ticking and answering when minimised (no rendering). |
| `set_input` did nothing in a window: keyboard state overwrote it every frame. | Keyboard only overrides while a key is held. |
| Port in use: the window started with no API and no message; headless died with a raw OS error. | Play mode tries the next 20 ports and shows which one it got. Headless says an engine is already there and how to use it. |
| `autbot call` used `{}` when its JSON argument did not parse. | It reports the JSON error. |

### MCP server
| Problem | Fix |
|---|---|
| Malformed lines were dropped without a reply. | Parse error (-32700) with `id: null`; invalid requests get -32600. |
| Protocol version was hard-coded. | Negotiates 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05. |
| Bad tool arguments came back as protocol errors. | Tool failures are `isError: true` results; an unknown tool is -32602. |
| The headless engine started by `mcp --headless` kept running after the client left. | It is stopped when stdin closes. The smoke test checks the port is free afterwards. |
| `--scene`, `--preset` and other flags were not passed to the engine it starts. | Passed through. |
| "Is an engine running" only tested that the port accepted a connection. | Real `GET /health` check that the answer comes from Autbot. |
| The tool list was written by hand in three places and had drifted. | One registry generates `describe`, MCP `tools/list`, `GET /tools`, `autbot tools` and `docs/tools-reference.md`. A test fails if the reference file is stale. |

### Settings, scenes, scripts
| Problem | Fix |
|---|---|
| Settings had no ranges. `msaa 3` crashed the renderer and a huge `tree_distance` asked for a GPU buffer larger than the device allows. | Every setting has a range, unit and description (`SETTING_INFO`); values are checked in the console, the API, scene files and the settings file. |
| A scene's settings overrode `--preset`, `--time` and `--set` on the command line. | Order is now: defaults, settings file, scene, the player's quality and display choices, `--preset`, `--set`, `--time`. |
| A scene that failed half-way through loading left the world half replaced. | The whole file is validated before anything is applied. Unknown or bad settings become warnings in the result. |
| Entity ids in a scene could collide or be zero; NaN positions were accepted. | Ids are renumbered when they clash; values are sanitised. |
| More than 128 terrain edits: the GPU used the first 128 and the CPU used all of them, so collision and visuals disagreed. | Edits stop at 128 with a clear error. (Since then the spatial edit grid lets the CPU and GPU both use every edit, up to 65,536: see TERRAIN_EDITS.md.) |
| glTF: a short accessor or an index past the end panicked; node transforms were ignored so multi-part models collapsed to the origin. | Bounds are checked, node hierarchy is applied, file size and vertex count are capped, only triangle lists are accepted. |
| Scripts: `spawn(...)` from the docs never worked because `spawn` is a reserved word in Rhai. | Works now (custom syntax), and `spawn_entity(...)` is an ordinary alias. |
| Scripts could loop forever, spawn without limit or flood the console. | Operation, call-depth and size limits; 262,144 entities; log lines per frame capped. |
| Compiled-script cache and error table grew for the life of the process; a fixed script kept its old error. | Pruned as entities and scripts go away; errors clear on recompile. |
| Console history and log grew without bound. | Capped. |
| `tp nan`, `set fov inf` and similar were accepted. | Refused. |

### Window, GPU and launch
| Problem | Fix |
|---|---|
| HUD in screenshots and `shot --hud` showed 0 nodes, 0 draws and a made-up 20 FPS. | A capture with the HUD renders a few timed warm-up frames first, so the numbers are measured. |
| No GPU, no surface or window creation failure ended in a Rust panic. | Plain-language message with what to try. Panics are also written to `autbot_crash.log`. |
| A zero-sized window (minimised) reconfigured the surface with 0x0. | Skipped until the window has a size again. |
| Surface lost, outdated or timed out was not handled in all cases; a "suboptimal" frame was thrown away. | Reconfigure and carry on; device loss is reported and the app exits cleanly. |
| A long frame after alt-tab or a breakpoint made the player fall through the world (huge dt). | dt is clamped; non-finite dt is ignored. |
| The game used a full core in the background. | Sleeps between frames when unfocused or minimised. |
| Unknown flags and bad values were ignored without a word. | Errors with suggestions, exit code 2. |
| `bench` with fewer than 100 frames indexed out of range for p99. | Fixed. |

## Open (outside this workstream)

| Where | Problem |
|---|---|
| `src/renderer.rs:20`, `:993` | (Fixed: the instance buffer grows, entities are chosen by projected size within `entity_budget`, and `render.entities` reports what was left out; see PERFORMANCE.md.) `MAX_ENTS` was 4096 and extra entities were silently not drawn. |
| `src/renderer.rs:18-19`, `:987-998` | Terrain nodes (8192) and HUD glyphs (16384) are also truncated silently. |
| `src/renderer.rs:1203-1205` | Screenshot readback ignores the `map_async` result and then `.expect("map readback")`. A lost device during a screenshot panics the engine. Should return an error. |
| `src/renderer.rs:918` | `add_entity_mesh` rebuilds the whole entity vertex and index buffers for every new mesh. Loading many glTF files is quadratic and the old data is never freed when meshes go away. |
| `src/renderer.rs:843` | `resize` trusts its caller for 0 and for sizes above the device limit. `main.rs` and the tools now guard this, but the renderer itself does not. |
| `src/forest.rs:236` | `partial_cmp(..).unwrap()` panics if the camera position is NaN. Callers are now guarded, but `total_cmp` would make it safe. |
| `src/forest.rs:266` | `collide` hard-codes tile sizes 128 and 64 instead of reading them from the layer config at `:120`. Changing one silently breaks tree collision. |
| `src/engine.rs:320`, `:181` | Every frame clones the full entity list and the stamp list. Fine for hundreds of entities, measurable at thousands. |
| `src/engine.rs:160` | `frame_times.remove(0)` on a Vec each frame. Use a `VecDeque`. |
| `src/noise.rs:55-63` | `fbm` is documented as -1..1 but reaches about +/-1.3. Golden values in `src/tests_noise.rs` pin today's output, so a change here is caught. |
| `src/noise.rs` `hash2` | Gives the same value for some mirrored coordinates, for example (-1,-1) and (1,1) with the same seed. May show as mirrored detail around the origin. |
| `src/treegen.rs:271` | `6.28` instead of `TAU`. Clippy treats it as an error; CI allows this one lint because changing it changes every tree. |
| `src/player.rs:24` | `crouch` is read from input and never used. |
| `src/renderer.rs:140`, `:250`, `src/forest.rs:70` | Unused fields (dead-code warnings). |
| `AGENTS.md`, `CLAUDE.md`, `README.md` | Still describe the old tool list and script API. Generate from `autbot tools --markdown` or link `docs/tools-reference.md`. |

## Known limits of this work

- Settings changed by an agent through the API are not written to `autbot_settings.json`;
  only the player's own menu and console changes are. This is deliberate.
- The Esc menu and controls screen were checked through screenshots and API-driven runs in a
  real window. Mouse clicks on menu rows are covered by unit tests of the hit-testing only.
- GPU tests do not run on hosted CI (no graphics card). Run `set AUTBOT_GPU_TESTS=1` then
  `cargo test --release` on a machine with one.
- `agent.rs` uses `Engine::ground`, `noise::terrain_*` and `player.pos` as a flat-world `Vec3`.
  The helpers are grouped at the top of the file so the planet work has one place to adapt.

# Second review (2026-12-24): what lies under the features

The whole engine was read again for ways to stop it, lose data or stall a frame. The first part of the fixes:

| Problem | Fix |
|---|---|
| A panic anywhere in a frame ended the program and lost the session. | `src/robust.rs`: some twenty parts of `Engine::update` and every tool handler run behind a guard. Faults are counted per part, logged to `autbot_faults.log`, shown in `get_state.faults`; the world is saved once to the slot `recovered`; a part that fails five times is off until the next load. |
| The glTF library panics or recurses without end on damaged files (cycles, float indices, images without a type), and buffers could name network paths. | One entry, `robust::import_gltf`: node depth and visits are bounded, URIs checked, non-finite floats cleaned, panics turned into errors. Used by scenes, animation, cloth and the asset library. |
| BeamNG mods: endless recursion in jbeam values and expressions, archives and folders without limits, symbolic links followed. | Depth, file count and size limits; links are not followed. |
| `partial_cmp().unwrap()` in a dozen sorts panicked on the first NaN, and one poisoned lock took down every later user. | `total_cmp`, and locks that go on after a panic. |
| Scripts could write NaN into transforms, run for seconds within the operation limit, and queue requests without bound. | Setters ignore non-finite numbers, a time limit, capped queues. |
| Long routes stalled the frame and reserved memory by the area between the end points. | 100 km limit, planning on worker threads while the game runs, failed NPC plans back off. |
| Static colliders for loose objects were placed at the stored `position[1]`, which for `snap_to_ground` is a height above the ground. | The drawn position is used, and only entities near a loose body are sent to the solver. |
| Files were written in place (a crash or full disk left half a file). | `robust::write_atomic`: a temporary file, synced, then renamed. |
| The plant lists needed a 392 MB storage binding; devices with less stopped at start. | The lists shrink to what the device allows. |
| Undo and redo saw only live entities: undoing a change to something that had streamed out made a second copy or did nothing. | The world store notes what a tool call changes in it (`Store::track_start`), and the journal merges that with the live differences. |
| One bad record made a whole world cell unreadable; a failed append dropped the cell; saves left out what they could not read. | Cells are read record by record, failed appends fall back to memory, and saves are refused when a cell cannot be read. |
| Autosaves stalled the game for as long as the world took to write. | `src/world/snapshot.rs`: entities are copied, stored cells go in as the lines they are, and a thread writes the file. |
| The HTTP library reserved or read whatever a client's Content-Length said, had no timeouts, and 64 silent connections shut everyone else out. | `src/http.rs`: a small server of our own with limits on headers, bodies, time and connections; a call takes one of the 64 places only while the engine works on it, and `/health` always answers. |
| A headless engine started by an MCP client stayed behind when the client was killed. | `headless --exit-with-parent` stops when its standard input closes. |
| Blender or a voice program that hung took the engine with it. | `robust::output_within` stops it after 10 (2) minutes. |
| Importing a model onto itself emptied its textures; two textures of one name overwrote each other; a `.gltf` was checked for as `.glb`. | Same-file checks, numbered names, the right extension. |
| Packages missed the files the game used, kept ones it had dropped, and could give the program the name of a folder. | `create_game` follows references, the package's marker lists its files. |
| `con`, `nul` and the like were accepted as slot, build, prefab, cutscene and mission names (on Windows those are devices). | Refused. |
| Systems that remember entity ids (population, player body, city tiers, hierarchy links, physics) kept them across `load_scene`. | They are cleared when a scene's entities replace the world's. |
| A city stayed in the world, with its roads, residents, traffic and plans, when a scene that did not mention entities (such as the start scene) was loaded; plans kept ids that belonged to other things afterwards. | A scene with a `universe` replaces the whole world (`Engine::leave_world`); plans are saved with scenes and loaded with the entities they name. |
