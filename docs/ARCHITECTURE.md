# Architecture

How the engine is put together: modules, threads, what happens in one frame, and how the world is kept in memory.
Rendering techniques are covered in more depth in [RENDERING.md](RENDERING.md), and the world functions in
[WORLD_GENERATION.md](WORLD_GENERATION.md).

This page describes version 0.1.0. Each section says which source file to read.

<!-- UPDATE-AFTER-MERGE: this whole page describes the flat-world engine. After the merges,
     re-check: module map (new modules for universe/planet/procgen, lighting, vegetation, Hi-Z),
     the frame diagram (new passes: GI, volumetric fog, TAA, depth pyramid), coordinates (f64 +
     floating origin replaces f32 camera-relative), terrain (quadtree per cube face instead of one
     plane) and every constant quoted here. -->

## Design in one paragraph

The world is a pure function of a seed. A small set of noise functions gives the height, forest density and
species mix at any point, and those functions exist twice with identical arithmetic: in Rust (`src/noise.rs`) for
physics, placement and agent queries, and in WGSL (`shaders/common.wgsl`) for the terrain and far forest.
Nothing is stored, so the world can be 80 km across with no data files. Vegetation near the camera is turned into
instance lists by worker threads and handed to the GPU, which culls and draws it without per-tree work on the CPU.
On top of that sits a small scene layer (entities, terrain edits, scripts) and one command language shared by the
in-game console, the HTTP API and MCP.

## Module map

```mermaid
flowchart TB
    subgraph Front["Front ends"]
        main["main.rs<br/>CLI, window, input"]
        api["api.rs<br/>HTTP JSON-RPC server"]
        mcp["mcp.rs<br/>MCP stdio bridge"]
    end
    subgraph Core["Engine core"]
        engine["engine.rs<br/>update loop, console commands,<br/>API methods, HUD"]
        player["player.rs<br/>walk / fly controller"]
        script["script.rs<br/>Rhai host, entity list"]
        scene["scene.rs<br/>entities, primitives, glTF"]
        settings["settings.rs<br/>settings, presets"]
    end
    subgraph World["World"]
        noise["noise.rs<br/>height, density, species"]
        terrain["terrain.rs<br/>CDLOD quadtree"]
        forest["forest.rs<br/>tile streaming, placement"]
        treegen["treegen.rs<br/>tree / rock meshes, LODs"]
    end
    subgraph GPU["Rendering"]
        renderer["renderer.rs<br/>buffers, pipelines, passes"]
        shaders["shaders/*.wgsl"]
    end
    main --> engine
    api --> engine
    mcp -. "HTTP" .-> api
    engine --> player
    engine --> script
    engine --> scene
    engine --> settings
    engine --> terrain
    engine --> forest
    engine --> renderer
    player --> noise
    player --> forest
    terrain --> noise
    forest --> noise
    script --> noise
    treegen --> renderer
    renderer --> shaders
    noise -. "same maths" .- shaders
```

| File | Lines | Responsibility |
| --- | --- | --- |
| `src/main.rs` | 540 | Command line, the five run modes, the winit window and input handling. |
| `src/engine.rs` | 1150 | `Engine`: owns everything, runs `update`, builds the per-frame data, implements console commands (`exec`) and API methods (`api`). |
| `src/renderer.rs` | 1280 | All wgpu resources and the frame's passes; screenshots. |
| `src/noise.rs` | 190 | The procedural world functions. |
| `src/terrain.rs` | 120 | Quadtree node selection for the terrain. |
| `src/forest.rs` | 400 | Vegetation tiles: request, generate, upload, evict; trunk collision; census. |
| `src/treegen.rs` | 610 | Procedural meshes for seven species with up to four LODs each. |
| `src/player.rs` | 150 | First-person controller. |
| `src/scene.rs` | 190 | `Entity`, primitive meshes, glTF loader. |
| `src/script.rs` | 270 | Rhai engine, script functions, the shared entity list. |
| `src/settings.rs` | 130 | `Settings` and presets. |
| `src/api.rs` | 100 | HTTP server thread and the blocking client. |
| `src/mcp.rs` | 150 | MCP server: tool table and the stdio loop. |

## Run modes

All modes build the same `Engine`; they differ in what drives it (`src/main.rs`).

| Mode | Loop | Renders |
| --- | --- | --- |
| window (default) | winit event loop, one `update` + `render_to` per redraw | every frame, to the swap chain |
| `headless` | waits up to 16 ms for an API request, then `update` | only when a `screenshot` is requested, to an offscreen texture |
| `shot` | `settle`, 60 updates, one render, exit | once |
| `bench` | fixed camera path, `update` + `render_to` per frame, waits for the GPU each frame | every frame, offscreen |
| `mcp` | reads stdin; a separate process from the engine | nothing (it forwards to an engine over HTTP) |

## Threads

```mermaid
flowchart LR
    subgraph EngineProcess["autbot.exe (engine)"]
        direction TB
        mainT["Main thread<br/>window events, Engine::update,<br/>scripts, API handlers, rendering"]
        pool["rayon worker pool<br/>generate_tile()"]
        rpc["'rpc' thread<br/>accepts HTTP connections"]
        req["one short-lived thread<br/>per HTTP request"]
        mainT -- "spawn job (tile key, world params, edits)" --> pool
        pool -- "channel: finished instance list" --> mainT
        rpc --> req
        req -- "channel: ApiRequest" --> mainT
        mainT -- "channel: reply" --> req
    end
    subgraph Bridge["autbot.exe mcp (separate process)"]
        mcpT["stdin / stdout loop"]
    end
    client["MCP client<br/>(Claude Code, Codex, ...)"] -- "stdio" --> mcpT
    mcpT -- "HTTP POST /rpc" --> rpc
    other["curl, scripts,<br/>autbot.exe call"] -- "HTTP POST /rpc" --> rpc
```

- **Main thread.** Everything that touches engine state runs here: input, physics, scripts, API methods, rendering.
  There are no locks around the world.
- **Worker pool** (rayon, one thread per CPU core). Only generates vegetation tiles. A job receives copies of what it
  needs (tile key, world parameters, a shared pointer to the terrain edits) and returns a list of instances through a
  channel.
- **HTTP threads.** The `rpc` thread accepts connections; each request gets its own thread that parses the JSON,
  sends an `ApiRequest` to the main thread through a channel and blocks until the reply arrives (up to 600 s).
  The main thread drains the channel at the start of each frame, so API calls are serialised between frames.
- **MCP bridge.** A separate process with a single thread. It holds no engine state.

`wait` is the one API call that does not reply immediately: the engine stores the reply handle with a wake-up time
and answers when simulated time has passed it, while continuing to serve other calls.

## One frame

Window mode, `WindowEvent::RedrawRequested` in `src/main.rs`:

```mermaid
flowchart TD
    A["Drain API requests<br/>Engine::handle_api"] --> B["Read keyboard state into Input"]
    B --> C["Engine::update(dt)"]
    subgraph U["Engine::update"]
        C1["advance time and time of day"] --> C2["Player::update<br/>move, gravity, collide"]
        C2 --> C3["Scripts::update<br/>entity scripts, then global scripts"]
        C3 --> C4["run queued cmd() commands,<br/>print script logs"]
        C4 --> C5["eye adaptation target"]
        C5 --> C6["Engine::stream(48)<br/>Forest::update + Renderer::upload_tiles"]
        C6 --> C7["answer finished wait calls"]
    end
    C --> C1
    C7 --> D["Engine::build_frame"]
    subgraph F["Engine::build_frame"]
        D1["camera, sun, 4 cascade matrices"] --> D2["Terrain::select (camera frustum)"]
        D2 --> D3["Terrain::select again for shadow casters"]
        D3 --> D4["entity draw list;<br/>tree: entities to the reserved tile"]
        D4 --> D5["Globals uniform, HUD glyphs"]
    end
    D --> D1
    D5 --> E["Renderer::render"]
    subgraph R["Renderer::render (one command buffer)"]
        E1["Compute: bake sky LUT"] --> E2["Compute: cull + LOD all instances<br/>for 5 views, finalize counts"]
        E2 --> E3["Compute: prepare grass tufts"]
        E3 --> E4["4 shadow passes:<br/>terrain, vegetation, entities"]
        E4 --> E5["Main HDR pass (MSAA):<br/>vegetation, entities, terrain,<br/>grass, sky, water"]
        E5 --> E6["Post pass to the screen:<br/>exposure, glow, ACES, HUD text"]
    end
    E --> E1
    E6 --> G["Present"]
```

Simulation uses a variable time step, capped at 0.1 s per frame. There is no fixed-step physics.

## Coordinates and precision

- World positions are 32-bit floats in metres. At the edge of the default world (40 km from the origin) a float
  resolves about 4 mm, which is enough for walking but is the reason the world is not larger.
- Rendering is **camera-relative**: every position is turned into an offset from the camera before it is multiplied
  by the view-projection matrix (the view matrix has no translation). This removes the jitter that large world
  coordinates would otherwise cause on the GPU.
- The projection is reverse-Z with an infinite far plane and a 0.1 m near plane, with a 32-bit float depth buffer,
  so a blade of grass at 10 cm and a mountain at 60 km are in the same depth range without z-fighting.

## Terrain

`src/terrain.rs`, `shaders/terrain.wgsl`

The terrain has no mesh data and no heightmap. One 32 x 32 grid of triangles is drawn once per visible quadtree
node, and the vertex shader computes each vertex's height from the world functions.

- **Quadtree.** 12 levels. Leaf nodes are 32 m across (1 m per vertex); each level doubles, up to 65.5 km. Four
  root nodes around the origin cover 131 km.
- **Selection** (`Terrain::select`). Starting at the roots, a node is split while the camera is closer than
  6 x the size of its children. Nodes outside the view frustum are dropped. A node's height range, needed for the
  frustum test, is estimated from nine height samples and cached. A typical view selects about 400 nodes.
- **CDLOD morphing.** Between 80 % and 98 % of a level's range, vertices slide towards the positions they will
  have in the next coarser grid. Neighbouring levels therefore meet without cracks and without a visible pop.
- **Shadow pass.** A second selection without frustum culling picks the nodes within 1.1 x `shadow_distance` so
  terrain outside the view can still cast shadows into it.
- **Far forest.** Where forest density is positive and the distance exceeds about 80 % of `tree_distance`, the
  vertex shader raises the surface by 15 to 20 m and the fragment shader paints tree crowns on it
  (see [RENDERING.md](RENDERING.md#far-canopy)).

## Vegetation streaming

`src/forest.rs`

```mermaid
sequenceDiagram
    participant M as Main thread (Forest::update)
    participant W as Worker pool
    participant G as GPU buffers
    M->>M: 1. take finished tiles from the channel (max 48 per frame)
    M->>G: write instances into the tile's slot, write its count
    M->>M: 2. evict tiles beyond radius + 1.5 tiles, free their slots
    M->>G: write count 0 for freed slots
    M->>M: 3. list missing tiles in range, nearest first
    M->>W: spawn generate_tile() for up to 96 pending tiles
    W-->>M: instance list (dropped if the world changed meanwhile)
```

- **Two layers.** Trees: 128 m tiles, one candidate position per 4.2 m cell, loaded within `tree_distance`.
  Ground cover (bushes, ferns, rocks): 64 m tiles, 2.1 m cells, loaded within `ground_distance`.
- **Fixed slots.** The GPU instance buffer is divided into slots of 1024 instances (16 bytes each: position and a
  packed species / rotation / scale word). Each layer owns enough slots to cover its radius. Loading a tile is one
  buffer write into a free slot; unloading is writing a zero count. Nothing is ever compacted or reallocated while
  moving.
- **Deterministic placement.** `generate_tile` walks the cells of a tile, jitters each position with a hash of the
  cell's global coordinates and the seed, and decides from the world functions whether something grows there and
  what. The same tile always produces the same trees, so tiles can be discarded and regenerated freely.
  See [WORLD_GENERATION.md](WORLD_GENERATION.md#vegetation-placement).
- **Invalidation.** A terrain edit or a change of seed bumps a version number, empties all slots and regenerates
  everything in range; results from older versions are ignored when they arrive.
- **CPU copy.** The instance lists of loaded tiles are also kept on the CPU for trunk collision and `census`.
- **Agent-placed trees.** Entities whose mesh is `tree:<species>` are written into one reserved slot, so they are
  culled, LOD-selected and lit exactly like generated trees.

`settle` (used by `shot`, `bench` and `screenshot`) simply repeats the streaming step with a larger upload budget
until no tiles are pending.

## GPU-driven culling and LOD

`shaders/cull.wgsl`, `Renderer::render`

The CPU never looks at individual trees when drawing. Each frame one compute dispatch runs a thread for every
instance slot entry (slots x 1024):

```mermaid
flowchart LR
    I["instance buffer<br/>(all loaded tiles)"] --> C{"cull thread<br/>per instance"}
    C -- "beyond max distance" --> X["discard"]
    C -- "pick LOD from distance / tree size" --> V{"for each of 5 views:<br/>camera + 4 shadow cascades"}
    V -- "bounding sphere outside frustum" --> X
    V -- "visible" --> L["append instance id to the list for<br/>(view, species, LOD)<br/>atomic counter = instance count<br/>of an indirect draw"]
    L --> D["draw_indexed_indirect<br/>one per (view, species, LOD)"]
```

- There are 5 views x 8 species slots x 4 LODs = 160 lists, each with a fixed capacity and an entry in the
  indirect-argument buffer. The culling thread increments the entry's instance count with an atomic add and writes
  its instance id at that position; a second tiny pass clamps counts to capacity.
- Drawing is then one `draw_indexed_indirect` per non-empty list type: 22 for the camera and 18 to 22 for
  each shadow cascade, regardless of how many trees are visible.
- Shadow views use cheaper LODs than the camera (at least LOD1 beyond the first cascade, LOD2 in the last) and
  skip ground cover in the two far cascades.
- The vertex shader reads the instance through the visible list, rebuilds rotation and scale from the packed word,
  and applies wind.

Only frustum and distance culling exist today. There is no occlusion culling: trees hidden behind a hill are still
drawn (see the roadmap).

## Level of detail

`src/treegen.rs`

Meshes are generated once at start-up from a species table (oak, birch, pine, spruce, bush, fern, rock).

| LOD | Trees | Used out to (high preset) |
| --- | --- | --- |
| 0 | Recursive branches (3 levels), leaf cards with alpha-to-coverage | `lod0` = 45 m |
| 1 | Fewer, thicker branches (2 levels), 22 % of the leaf cards at 2.1 x size | `lod1` = 170 m |
| 2 | **Voxel crown**: the foliage volume voxelised and only the surface cubes kept, plus a trunk | `lod2` = 600 m |
| 3 | A 12-triangle crown | `tree_distance` = 3000 m |
| far | No geometry: the canopy layer in the terrain shader | horizon |

Triangle counts per tree: LOD0 2,228 (oak) to 5,184 (spruce); LOD1 208 to 332; LOD2 272 to 480; LOD3 12.
Note that the voxel crown (LOD2) currently has more triangles than LOD1 for the broadleaf species; it is used
because it holds the crown's silhouette and density better at a distance, not because it is cheaper.

Bushes, ferns and rocks have two LODs. Distances are divided by the tree's scale (never below 0.5), so big trees
hold detail longer. Near the tree distance, trees dither out while the canopy layer fades in.

## Lighting

`Engine::sun`, `shaders/sky.wgsl`, `shaders/common.wgsl`. Details in [RENDERING.md](RENDERING.md).

- One directional light: the sun by day, a dim bluish moon by night. Its colour comes from an air-mass
  approximation of atmospheric extinction, so it reddens near the horizon.
- Four cascaded shadow maps with texel snapping and 3 x 3 filtering.
- A single-scattering sky is integrated every frame into a 256 x 128 lookup texture. The sky dome, the ambient
  light and the fog colour all read from it, so they stay consistent through the day.
- Analytic height fog and a blue aerial-perspective term.
- No global illumination, no reflections other than sky on water, no local lights. `emissive` entities glow but
  do not light their surroundings.

## Scene layer

`src/scene.rs`, `src/script.rs`, `src/engine.rs`

- **Entities** live in a single `Vec<Entity>` owned by the script context, so scripts and the engine see the
  same list. Each frame the engine converts them to draw items (model matrix relative to the camera, colour,
  emissive). All entity meshes share one vertex and index buffer; a glTF file is appended on first use.
- **Terrain edits** are a list of stamps. The list is uploaded to the GPU (first 128) and applied in both the
  Rust and WGSL height functions.
- **Scripts** are compiled Rhai ASTs cached by source text. See [SCRIPTING.md](SCRIPTING.md).
- **Commands.** `Engine::exec` implements the console language; `Engine::api` implements API methods and calls
  `exec` for `command`. MCP tools map one-to-one onto API methods.

## Where to change things

| To change... | Look at |
| --- | --- |
| the shape of the land | `terrain_height_base` in `src/noise.rs` **and** `shaders/common.wgsl` (keep them identical) |
| where trees grow, which species | `forest_density`, `conifer_factor`, `generate_tile` (`src/noise.rs`, `src/forest.rs`) and their WGSL twins |
| what a species looks like | `species_catalog` and the builders in `src/treegen.rs` |
| a console command | `Engine::exec` and the `HELP` text in `src/engine.rs` |
| an API method / MCP tool | `Engine::api`, `API_METHODS` in `src/engine.rs`, and the `TOOLS` table in `src/mcp.rs` |
| a script function | `Scripts::new` in `src/script.rs`, and `SCRIPT_DOC` in `src/engine.rs` |
| a setting or preset | `src/settings.rs` (and `Globals` in `src/renderer.rs` + `shaders/common.wgsl` if shaders need it) |
| a render pass | `Renderer::render` in `src/renderer.rs` |
