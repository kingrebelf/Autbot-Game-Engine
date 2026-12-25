# Architecture

How the engine is put together: modules, threads, what happens in one frame, and where to change things.
The topics have their own pages: [UNIVERSE.md](UNIVERSE.md), [PROCGEN.md](PROCGEN.md),
[VEGETATION.md](VEGETATION.md), [RENDERING.md](RENDERING.md), [PERFORMANCE.md](PERFORMANCE.md).

This page describes version 0.1.0: about 21,000 lines, 17,600 of Rust in `src/` and 2,900 of WGSL in `shaders/`.

## Contents

- [Design in one paragraph](#design-in-one-paragraph)
- [Module map](#module-map)
- [Run modes](#run-modes)
- [Threads](#threads)
- [One frame](#one-frame)
- [Coordinates and precision](#coordinates-and-precision)
- [Terrain](#terrain)
- [Vegetation](#vegetation)
- [Scene layer](#scene-layer)
- [The tool registry](#the-tool-registry)
- [Tests](#tests)
- [Where to change things](#where-to-change-things)

## Design in one paragraph

The world is a pure function of a description and a seed. A star system is a small tree of bodies; each body's
terrain is a recipe of noise layers that exists twice with identical arithmetic, in Rust for physics, placement
and queries and in WGSL for the terrain mesh and far forest. Nothing is stored, so a planet 640 km across needs
no data files. Vegetation near the camera is turned into instance lists by worker threads and handed to the GPU,
which culls and draws it without per-tree work on the CPU. Models and textures are generated at start-up. On top
sits a small scene layer (entities, terrain edits, scripts) and one registry of tools shared by the HTTP API, MCP
and the command line, next to a console for the player.

## Module map

```mermaid
flowchart TB
    subgraph Front["Front ends"]
        main["main.rs<br/>CLI, window, input"]
        ui["ui.rs<br/>menu, controls screen"]
        api["api.rs<br/>HTTP server"]
        mcp["mcp.rs<br/>MCP stdio bridge"]
    end
    subgraph Core["Engine core"]
        engine["engine.rs<br/>update loop, console,<br/>core tools, HUD"]
        tools["tools.rs<br/>tool registry"]
        agent["agent.rs<br/>agent tools"]
        player["player.rs<br/>walk / fly / orbit"]
        script["script.rs<br/>Rhai host, entities"]
        scene["scene.rs<br/>entities, primitives, glTF"]
        settings["settings.rs"]
    end
    subgraph World["World"]
        universe["universe.rs<br/>bodies, orbits, frames"]
        procgen["procgen.rs<br/>noise, recipes, biomes"]
        terrain["terrain.rs<br/>cube-sphere quadtree"]
        forest["forest.rs<br/>tile streaming, placement"]
    end
    subgraph Assets["Generated at start"]
        treegen["treegen.rs<br/>24 archetypes, LODs"]
        vegtex["vegtex.rs, groundtex.rs<br/>textures"]
        impostor["impostor.rs<br/>impostor atlases"]
    end
    subgraph GPU["Rendering"]
        renderer["renderer.rs<br/>buffers, pipelines, passes"]
        parts["shadows.rs, culling.rs,<br/>hiz.rs, postfx.rs, perf.rs"]
        shaders["shaders/*.wgsl"]
    end
    main --> engine
    main --> ui
    api --> tools
    mcp -. "HTTP" .-> api
    tools --> engine
    tools --> agent
    agent --> engine
    engine --> player
    engine --> script
    engine --> scene
    engine --> settings
    engine --> universe
    engine --> terrain
    engine --> forest
    engine --> renderer
    universe --> procgen
    player --> procgen
    terrain --> procgen
    forest --> procgen
    treegen --> renderer
    vegtex --> renderer
    impostor --> renderer
    renderer --> parts
    renderer --> shaders
    procgen -. "same maths" .- shaders
```

| File | Lines | Responsibility |
| --- | --- | --- |
| `src/main.rs` | 1,310 | Command line, run modes, the window and input handling, settings file. |
| `src/engine.rs` | 2,310 | `Engine`: owns everything, runs `update`, builds the per-frame data, implements the console commands and the core tools. |
| `src/tools.rs` | 930 | The tool registry: names, parameters, validation, descriptions. Everything an agent can call is listed here once. |
| `src/studio/` | 3811 | Autbot Studio, the visual editor: egui panels over the engine view, picking, gizmos, inspector; every edit is a tool call (docs/STUDIO.md). |
| `src/agent.rs` | 1,820 | Agent tools built on the core: queries and bulk edits, batch, raycast, site search, camera paths, stepping and play-tests, recording, events, profiling, linting, scene diff. |
| `src/editor/` | 2,300 | Change journal: every mutating tool call recorded with author, workspace and before/after; undo/redo, transactions, rollback, workspaces with region claims. Hooked into `tools::call`. See [EDITING.md](EDITING.md). |
| `src/api.rs` | 480 | HTTP server threads, request envelope and error codes, the blocking client used by `call` and `mcp`. |
| `src/mcp.rs` | 440 | MCP server on stdio. |
| `src/ui.rs` | 420 | The controls screen and the `Esc` menu. |
| `src/universe.rs` | 1,200 | Universe > Galaxy > StarSystem > Body; the simulation clock's geometry: Kepler orbits, rotations, frames, spheres of influence, bulk properties from any two values, gravity and tide, sun direction, phases and eclipses. |
| `src/world/` | 1,700 | World streaming: cube-sphere cell keys per body (`cells.rs`), the world store of unloaded entities with its encode/decode/spill thread (`store.rs`), what should be live (`stream.rs`), the per-frame step, tools and saves (`mod.rs`). See [WORLD_STREAMING.md](WORLD_STREAMING.md). |
| `src/physics.rs` | 570 | Materials, mass and volume of entities, air density, and the rigid-body step for dynamic entities (gravity, buoyancy, drag, ground contact). See [PHYSICS.md](PHYSICS.md). |
| `src/animgraph/` | 2,400 | Animation graphs: the JSON definition and its checks (`def.rs`), the runtime of state machines, blend spaces, layers, root motion and events (`eval.rs`), the tools and script functions (`mod.rs`). Each frame it writes an animated entity's local pose to `anim::Inst::pose`, which skinning reads. See [ANIMATION_GRAPHS.md](ANIMATION_GRAPHS.md). |
| `src/placement.rs`, `src/validate.rs` | 2,800 | Entity bounds (oriented boxes from primitives and mesh bounds), the placement rule table (`rules/placement.json`), a spatial grid of entity boxes with ray casts, the resting-pose solver (`place_on_surface`), the world validator and its fixes (`validate_world`, `fix_world`). Pure over a `Ground` trait, so unit-tested without the engine. See [PLACEMENT.md](PLACEMENT.md). |
| `src/builds.rs` | 560 | Build captures (views and frame times in `builds/<label>/`) and comparisons: RMSE, SSIM, diff heatmaps, frame-time regressions. See [BUILDS.md](BUILDS.md). |
| `src/destruction.rs` | 1,220 | Destruction profiles, the wood toughness model, per-tree change records applied to generated tiles (`Forest::edits`), felling physics, loose slots for falling trees, the destruction tools, console commands and saves. See [DESTRUCTION.md](DESTRUCTION.md). |
| `src/breakables/` | 3,900 | Objects and buildings that break: materials and energies (`material.rs`), cutting into pieces (`fracture.rs`), opening kit buildings into parts (`building.rs`), the support graph (`support.rs`), blast waves (`blast.rs`, `explode.rs`), debris budget, records and `hit_entity` (`mod.rs`). See [DESTRUCTION.md](DESTRUCTION.md). |
| `src/procgen.rs` | 910 | Seeded 3D noise, terrain recipes, biome rules, scatter rules, presets. Twin of `shaders/planet.wgsl`. |
| `src/stamp_grid.rs` | 700 | Terrain edits with their spatial hash grid (`Stamps`), and the GPU form of both. See [TERRAIN_EDITS.md](TERRAIN_EDITS.md). |
| `src/noise.rs` | 190 | Hash and noise helpers shared with `shaders/common.wgsl`. |
| `src/terrain.rs` | 280 | Quadtree node selection on the six faces of the cube-sphere. |
| `src/forest.rs` | 560 | Vegetation tiles: request, generate, upload, evict; placement rules; trunk collision; census. |
| `src/treegen.rs` | 1,250 | Procedural meshes for the 24 archetypes and their levels of detail. |
| `src/vegtex.rs`, `src/groundtex.rs`, `src/vegtex_gpu.rs` | 1,510 | Procedural bark and leaf textures, ground textures from the photo scans in `assets/scans`, and their upload. |
| `src/impostor.rs` | 240 | Bakes the tree impostor atlases on the CPU. |
| `src/renderer.rs` | 1,670 | wgpu resources and the frame's passes; screenshots. |
| `src/ent_draw.rs` | 580 | Which entities are drawn (projected size, dissolve band, budget, shadow casters per cascade) and the sub-allocated arena that holds every entity mesh. See [PERFORMANCE.md](PERFORMANCE.md#entities-at-city-scale). |
| `src/shadows.rs` | 170 | Shadow cascade fitting and update scheduling. |
| `src/culling.rs` | 50 | Per-frame inputs of the GPU culling pass. |
| `src/hiz.rs` | 200 | The depth pyramid for occlusion culling. |
| `src/postfx.rs` | 270 | The post-processing chain and its history targets. |
| `src/perf.rs` | 300 | GPU timestamp queries per stage and CPU timings. |
| `src/player.rs` | 720 | First-person controller on a sphere: walking, wading, swimming and diving, flying, free fall and orbit under the bodies' gravity, air and water drag. |
| `src/character/` | 1550 | Third-person character (docs/CHARACTER.md): the locomotion motor `player.rs` runs when the view is third person (curves, sprint, crouch, coyote time, jump buffer, slopes, ground snap), the procedural mannequin body, `drive_animation` (the one adapter to the animation system), the body entity, tools and scene save/load. |
| `src/camera3p.rs` | 330 | Third-person spring-arm camera: critically damped springs, collision pull-in along the boom, aim mode. |
| `src/scene.rs` | 410 | `Entity`, primitive meshes, glTF loader. |
| `src/sceneedit/` | 2,100 | Scene editing tools (category `editor`): parent/child links that children follow (`xform.rs`), the shared selection, gizmo transforms, duplication, prefabs (`prefab.rs`), hot reload by polling file times (`hotreload.rs`). Runs each frame from `agent::tick`. See SCENE_EDITING.md. |

| `src/assets/` | 4,900 | Asset Manager: library roots, the background index (`index.rs`), offline search (`search.rs`), import and licences (`import.rs`), LODs, collision, thumbnails, skeleton checks, glTF/OBJ/GLB helpers (`geom.rs`). See [ASSETS.md](ASSETS.md). |
| `src/script.rs` | 870 | Rhai engine, script functions, the shared entity list. |
| `src/settings.rs` | 660 | Settings with ranges and documentation, presets. |

## Run modes

All modes build the same `Engine`; they differ in what drives it (`src/main.rs`).

| Mode | Loop | Renders |
| --- | --- | --- |
| `play` (default) | window event loop, one update and one frame per redraw | every frame, to the window |
| `headless` | waits for API requests, updates in between | only when a tool asks for an image, off-screen |
| `shot` | settle streaming, render once, exit | once, off-screen |
| `bench` | fixed camera path, waits for the GPU each frame | every frame, off-screen |
| `mcp` | reads stdin; a separate process from the engine | nothing (it forwards to an engine over HTTP) |
| `call`, `tools` | one request or one printout, then exit | nothing |

## Threads

```mermaid
flowchart LR
    subgraph EngineProcess["autbot.exe (engine)"]
        direction TB
        mainT["Main thread<br/>window events, Engine::update,<br/>scripts, tools, rendering"]
        pool["worker pool<br/>generate_tile()"]
        rpc["HTTP threads"]
        mainT -- "job: tile key, body, edits" --> pool
        pool -- "finished instance list" --> mainT
        rpc -- "request" --> mainT
        mainT -- "reply" --> rpc
    end
    subgraph Bridge["autbot.exe mcp (separate process)"]
        mcpT["stdin / stdout loop"]
    end
    client["MCP client"] -- "stdio" --> mcpT
    mcpT -- "HTTP POST /rpc" --> rpc
    other["curl, scripts,<br/>autbot.exe call"] -- "HTTP POST /rpc" --> rpc
```

- **Main thread.** Everything that touches engine state runs here: input, physics, scripts, tools.
- **Render thread** (`render`, in the game window). Turns the finished frame into GPU commands, hands them in and shows
  the picture, while the main thread already runs `Engine::update` for the next one. `Engine::renderer` is lent to it
  (`src/render_ahead.rs`): code on the main thread that reaches for the renderer meanwhile waits until it is back, so
  nothing has to be locked and the order of uploads stays the same. Everything off-screen draws on the main thread.
  There are no locks around the world.
- **Worker pool** (rayon). Generates vegetation tiles, and at start-up the meshes, textures and impostors.
- **World store thread** (`world-store`, one plain thread). Encodes unloaded cells, decodes cells coming back and
  writes and reads cell files when RAM runs short (see [WORLD_STREAMING.md](WORLD_STREAMING.md)).
- **HTTP threads.** A request is parsed and validated, sent to the main thread through a channel and answered
  when the main thread has run it. The main thread takes requests between frames, so calls are serialised.
- **MCP bridge.** A separate process that holds no engine state.

## One frame

```mermaid
flowchart TD
    A["Run pending tool calls"] --> B["Read input"]
    B --> C["Engine::update(dt)"]
    subgraph U["update"]
        C0["world streaming: finished cell loads join,<br/>far cells leave for the world store"] --> C1["advance time: bodies move and rotate"]
        C1 --> C2["Player::update<br/>gravity, movement, collision,<br/>sphere-of-influence changes"]
        C2 --> C3["scripts: entity scripts, then global scripts"]
        C3 --> C4["queued cmd() commands, events"]
        C4 --> C5["vegetation streaming:<br/>collect finished tiles, upload, request new ones"]
    end
    C --> C0
    C5 --> D["Build the frame"]
    subgraph F["build"]
        D1["render frame at the camera (floating origin),<br/>sun direction, shadow cascade plan"] --> D2["terrain quadtree selection<br/>for the view and for shadows"]
        D2 --> D3["entity draw list, uniforms, HUD text"]
    end
    D --> D1
    D3 --> E["Renderer::render"]
    subgraph R["render (one command buffer)"]
        E1["compute: sky lookup, cull tiles,<br/>cull instances, grass"] --> E2["shadow cascades that are due"]
        E2 --> E3["sky occlusion map"]
        E3 --> E4["main pass"]
        E4 --> E5["Hi-Z pyramid"]
        E5 --> E6["post-processing, HUD"]
    end
    E --> E1
    E6 --> G["Present"]
```

In a window the simulation uses the real frame time, capped at 0.1 s per frame. The `step` and `play_test`
tools advance it with fixed steps instead, which makes tests repeatable. The passes are described in
[RENDERING.md](RENDERING.md#the-frame).

## Coordinates and precision

See [UNIVERSE.md](UNIVERSE.md#why-f64-and-the-floating-origin). In short: simulation in f64 in the body-fixed
frame of the dominant body; a camera-centred f32 render frame for the GPU, rebuilt every frame; fixed-point
positions for noise so the CPU and GPU generators agree everywhere on the sphere; reverse-Z depth with an
infinite far plane.

## Terrain

`src/terrain.rs`, `shaders/terrain.wgsl`, `shaders/planet.wgsl`

The terrain has no mesh data and no height map. Each body is a cube-sphere: six faces, each a quadtree. One
32 x 32 grid of triangles is drawn per selected node, and the vertex shader computes each vertex's position
on the sphere and its height from the body's terrain recipe.

- **Selection.** A node is split while the camera is close relative to its size, down to leaves about 32 m
  across. Nodes outside the view and nodes behind the horizon are dropped. A second selection picks the nodes
  that can cast shadows into the view.
- **Morphing.** Near the edge of a level's range, vertices slide towards their positions in the next coarser
  grid, so levels meet without cracks or popping (the CDLOD technique).
- **Far forest.** Beyond the tree distance the terrain shader paints the canopy
  ([VEGETATION.md](VEGETATION.md#grass-and-the-far-canopy)).
- **Water** uses the same nodes wherever the ground dips below sea level.

## Vegetation

`src/forest.rs`, `shaders/cull_tiles.wgsl`, `shaders/cull.wgsl`, `shaders/veg.wgsl`

```mermaid
sequenceDiagram
    participant M as Main thread
    participant W as Worker pool
    participant G as GPU
    M->>M: take finished tiles from the channel
    M->>G: write instances into the tile's slot
    M->>M: free slots of tiles that went out of range
    M->>W: generate_tile() for missing tiles, nearest first
    W-->>M: instance list (dropped if the world changed meanwhile)
    G->>G: each frame: cull tiles, cull instances, choose LOD, write draw lists
    G->>G: indirect draws per archetype and LOD
```

- **Fixed slots.** GPU instance memory is divided into slots of 1,024 instances. Loading a tile is one buffer
  write into a free slot; nothing is compacted while moving.
- **Deterministic placement.** The same tile always produces the same plants, so tiles can be discarded and
  regenerated freely.
- **Invalidation.** A terrain edit, a recipe change or a move to another body regenerates what is in range;
  results from before the change are ignored when they arrive.
- **CPU copy.** Instance lists of loaded tiles are kept for trunk collision and `census`.

Details: [VEGETATION.md](VEGETATION.md).

## Scene layer

`src/scene.rs`, `src/script.rs`, `src/engine.rs`

- **Entities** live in one list owned by the script context, so scripts and the engine see the same data. Each
  belongs to a body and, by its position, to a world cell; the entities of far cells are unloaded into the world
  store and come back as the camera nears ([WORLD_STREAMING.md](WORLD_STREAMING.md)). All entity meshes share one vertex and index buffer; a glTF file is appended on first use.
- **Terrain edits** are a list of up to 262,144 stamps per scene, kept per body with a spatial hash grid
  (`src/stamp_grid.rs`) that both height functions use, so each query visits only the edits near it. The grid and
  the edits go to the GPU in one storage buffer, re-sent only when they change. See [TERRAIN_EDITS.md](TERRAIN_EDITS.md).
- **Scripts** are compiled Rhai programs, cached by source text. See [SCRIPTING.md](SCRIPTING.md).
- **Events** (entity spawned, player landed, script events, ...) are kept in a ring buffer for `poll_events`.
- **Scenes** are the JSON form of all of the above plus the universe and settings. See [SCENES.md](SCENES.md).

## The tool registry

`src/tools.rs` holds one table with every tool's name, category, parameters (type, range, description), return
shape and handler. Five things read it, so they cannot drift apart:

- the HTTP dispatcher and its parameter validation (including the "did you mean" messages)
- MCP `tools/list`
- `describe_engine` and `describe_tool`
- `autbot tools` and `autbot tools --markdown`
- the test that compares `docs/tools-reference.md` with the generated reference

The player's console (`Engine::exec`) is a separate, smaller command language; the `command` tool runs a
console line.

Every call goes through `tools::call`, which takes off the optional `_agent` and `_workspace` parameters,
validates, and runs the tool through `editor::run_tool`. For a tool that changes the world (its `edits` flag, or
its name: `spawn_*`, `set_*`, `edit_*`, `batch`...) the editor captures entity fingerprints, terrain edits,
scripts and settings before and after the outermost call and records only what changed in the journal
([EDITING.md](EDITING.md)). Nested calls (inside `batch`) belong to the outer call.

## Tests

- `cargo test --release` runs about 90 unit tests (noise and placement stability, recipes, the universe model,
  settings, scene loading, the tool registry, the request envelope) and the command-line tests in `tests/cli.rs`.
- Tests that need a graphics card run when `AUTBOT_GPU_TESTS=1` is set.
- `tests/agent_smoke.py http --port N` and `mcp --port N` exercise a running engine through both transports.
- The noise tests pin exact output values, because the generator is the save format: a change in its output
  would move every hill and tree in every saved scene.

See [BUILDING.md](BUILDING.md#tests).

## Where to change things

| To change... | Look at |
| --- | --- |
| the default star system | `src/universe.rs` |
| the shape of the land | a terrain recipe ([PROCGEN.md](PROCGEN.md)); for new noise kinds, `src/procgen.rs` **and** `shaders/planet.wgsl` (keep them identical) |
| where plants grow, which species | `generate_tile` in `src/forest.rs`; `forest_density` and `conifer_factor` in `src/procgen.rs` and their WGSL twins |
| what a species looks like | `species_catalog` and the builders in `src/treegen.rs`; textures in `src/vegtex.rs` |
| a console command | `Engine::exec` and the `HELP` text in `src/engine.rs` |
| an agent tool | the table in `src/tools.rs`, the handler in `src/agent.rs` or `src/engine.rs`; then regenerate `docs/tools-reference.md` |
| a script function | `src/script.rs` |
| a setting or preset | `src/settings.rs` |
| how surfaces are lit | `lit()` in `shaders/lighting.wgsl` |
| a render pass | `Renderer::render` in `src/renderer.rs`; post-processing in `src/postfx.rs` and `shaders/postfx.wgsl` |
| the menu or controls screen | `src/ui.rs` |
