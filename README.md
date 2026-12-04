# Autbot Engine

An agent-native open-world engine, inspired by the dense forest renderers shown in
"The Next Generation Of Open Worlds" (PredCaliber), such as Toni Macaroni's Chlorophyll.
Written from scratch in Rust on wgpu (DX12 / Vulkan / Metal).

The default world is an 80 km x 80 km procedural forest. Its terrain, rivers, lakes and
hundreds of millions of trees are generated deterministically from a seed, so nothing
is stored on disk. You can walk it, run it, fly it, and hand it to Claude Code, Codex or
any MCP client to build on.

## Quick start (Windows)

    autbot.exe                     play (window); agent API on http://127.0.0.1:7777/rpc
    autbot.exe --preset ultra      max draw distance (trees to 5 km, 4096 shadows)
    autbot.exe --scene scenes\vertical_slice.json
    autbot.exe bench               timed fly-through over the forest, prints ms/frame
    autbot.exe shot --out a.png --cam 0,0,60,30,-8    one screenshot, then exit
    autbot.exe headless            no window; agents render on demand
    autbot.exe mcp                 MCP server on stdio (starts the engine if needed)
    autbot.exe call get_state      call the running engine from a shell

Other flags are `--size 2560x1440`, `--fullscreen`, `--port N`, `--set key=value`, and
`--time 18.5`. You can also put settings in an `autbot_settings.json` file.

## Controls

| Key | Action |
| --- | --- |
| WASD + mouse | move and look |
| Shift | run (walk mode) or 6x speed (fly) |
| Space | jump (walk) or up (fly) |
| Ctrl / C | down (fly) |
| F | toggle fly (admin) |
| N | toggle noclip (admin) |
| Mouse wheel | fly speed |
| ` or T | console |
| F1 | HUD |
| F2 | screenshot |
| Esc | release the mouse |

### Admin console commands

    fly | noclip | walk           speed <m/s> | speed walk|run|jump <v>
    tp <x> <z> [y]                up [m] | pos | look <yaw> <pitch> | respawn
    time <hours> | timescale <x>  preset low|medium|high|ultra
    set <key> <value> | get <key> | settings      e.g. set tree_distance 6000
    seed <n>                      generate a new world
    spawn <mesh> [x y z] | delete <id> | entities
    flatten [r] [h] | raise [r] [h] | clear [r] | undo_terrain
    census [r] | script <rhai> | save <f.json> | load <f.json> | screenshot [path]
    admin on|off | hud | quit

## How it renders that much forest

| System | Technique |
| --- | --- |
| Terrain | CDLOD quadtree with 12 levels (32 m to 131 km) and one shared 32x32 grid. Heights are evaluated procedurally in the vertex shader, and CPU physics uses the same functions bit for bit. Vertex morphing prevents cracks and pops. |
| Vegetation streaming | 128 m tree tiles and 64 m ground-cover tiles are generated on worker threads around the camera and copied into a fixed GPU slot pool. No per-frame CPU work per tree. |
| GPU-driven culling | One compute pass tests every resident instance against the camera and four shadow cascades. It picks a LOD, appends to per-(view, species, LOD) visible lists, and builds indirect draw arguments. All vegetation takes about 30 indirect draws. |
| LOD chain | LOD0 has full branches with alpha-to-coverage leaf cards. LOD1 has reduced branches with larger cards. LOD2 is a **voxel crown** (foliage voxelised into surface cubes). LOD3 is a 12-triangle crown. Distances scale with tree size. |
| Far forest | Past the tree distance, forests become a **canopy layer** in the terrain shader: raised by forest density, with individual crowns from cellular noise. The forest reaches the horizon at no per-tree cost. |
| Lighting | 4-cascade shadow maps (LOD0 casters in the first cascade, for dappled light). A physically based single-scattering sky is baked into a LUT every frame and drives the sky, fog, ambient and aerial perspective. Foliage gets wrap lighting, translucency and baked crown AO. |
| Extras | Procedural grass (compute-prepped tufts, vertex-only blades), wind, water with Fresnel and sky reflections, clouds and stars, reverse-Z infinite projection, MSAA 4x, ACES, and eye adaptation under the canopy. |

Quality presets set the tree distance, LOD distances, shadow resolution and grass radius.
`ultra` draws individual trees to 5 km, and the canopy continues past that.

## For agents

See [AGENTS.md](AGENTS.md). In short, call `describe_engine` first, then use
`screenshot` to see. Everything can be built through tools or plain-text files:
terrain edits, entities, glTF imports, Rhai gameplay scripts and scene JSON.

### Claude Code

Add this to `.mcp.json` in your project, or run `claude mcp add autbot -- C:\path\to\autbot.exe mcp`:

```json
{ "mcpServers": { "autbot": { "command": "C:\\path\\to\\autbot.exe", "args": ["mcp"] } } }
```

### Codex

Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.autbot]
command = "C:\\path\\to\\autbot.exe"
args = ["mcp"]
```

Use `["mcp", "--headless"]` if the agent should work without opening a window.

Anything else can POST JSON to `http://127.0.0.1:7777/rpc`, for example
`{"method":"command","params":{"line":"fly"}}`.

## Building from source

    cargo build --release          (Rust 1.85+, any DX12/Vulkan/Metal GPU)

The source is under `src/` and the shaders are in `shaders/*.wgsl`. Shaders are embedded at build time.
