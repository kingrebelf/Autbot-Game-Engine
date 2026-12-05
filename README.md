# Autbot Engine

An open-world game engine that people can play and AI agents can build in.
The default world is a star system: a 320 km radius procedural planet with forests, mountains, lakes and seas, a moon and a desert planet, all of which you can walk on, fly over and orbit.
Nothing is stored on disk: terrain and trees are generated from a seed while you move.

![Aerial view of the default world](docs/images/hero.jpg)

## Play in three steps (Windows)

1. **Get it.** Put `autbot.exe` in this folder. Either download a release build, or
   build it yourself: double-click `setup.bat` to check your PC, then run `setup.bat -Build`.
2. **Start it.** Double-click `play.bat`. A window opens in the forest.
3. **Move.** Mouse to look, `W` `A` `S` `D` to walk, `Shift` to run, `Space` to jump,
   `F` to fly. `Esc` frees the mouse, a click takes it back. Close the window to quit.

<!-- UPDATE-AFTER-MERGE: step 1 - add the GitHub Releases link once a release exists.
     step 2 - the audit branch adds "Play Autbot.bat", an Esc menu and an in-game help
     overlay; rename the launcher here and in docs/GETTING_STARTED.md and re-check Esc. -->

## Controls

| Key | Action |
| --- | --- |
| Mouse | look around |
| W A S D | move |
| Shift | run (on foot), 6x speed (flying) |
| Space | jump (on foot), go up (flying) |
| Ctrl or C | go down (flying) |
| F | fly on / off |
| N | noclip on / off (fly through everything) |
| Mouse wheel | flying speed |
| ` (backtick) or T | open the console; Enter runs a command, Esc closes it |
| F1 | show / hide the HUD |
| F2 | save a screenshot to `screenshots\` |
| Esc | release the mouse (click the window to take it back) |

## Command line

    autbot.exe                     play in a window; agent API on http://127.0.0.1:7777/rpc
    autbot.exe --preset ultra      quality preset: low, medium, high (default), ultra
    autbot.exe --scene FILE.json   load a scene at start (its settings replace the preset)
    autbot.exe headless            no window; agents render on demand
    autbot.exe mcp                 MCP server on stdio (starts the engine if needed)
    autbot.exe shot --out a.png --cam 0,0,60,30,-8     one screenshot, then exit
    autbot.exe bench               timed fly-through, prints ms per frame
    autbot.exe call get_state      call the running engine from a shell
    autbot.exe help                print the top of this file

Flags: `--size 1920x1080`, `--fullscreen`, `--port N`, `--set key=value`, `--time 18.5`,
`--settings FILE.json`, `--no-api`, `--hud`, `--frames N`. Details: [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

## Documentation

| If you want to... | Read |
| --- | --- |
| install, start and look around | [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) |
| know every control and console command | [docs/PLAYING.md](docs/PLAYING.md) |
| drive the engine from an AI agent or a script | [AGENTS.md](AGENTS.md), [docs/AGENT_API.md](docs/AGENT_API.md) |
| write gameplay scripts | [docs/SCRIPTING.md](docs/SCRIPTING.md) |
| read or write scene files | [docs/SCENES.md](docs/SCENES.md) |
| change quality and world settings | [docs/SETTINGS.md](docs/SETTINGS.md) |
| understand how it works | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/RENDERING.md](docs/RENDERING.md), [docs/WORLD_GENERATION.md](docs/WORLD_GENERATION.md) |
| measure performance | [docs/PERFORMANCE.md](docs/PERFORMANCE.md) |
| build from source | [docs/BUILDING.md](docs/BUILDING.md) |
| fix a problem | [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md), [docs/FAQ.md](docs/FAQ.md) |
| see worked examples | [examples/README.md](examples/README.md) |

## What it is

Autbot Engine is written from scratch in Rust on [wgpu](https://wgpu.rs) (Vulkan or DirectX 12 on Windows).
It is about 6,400 lines: `src/*.rs` and `shaders/*.wgsl`. The approach was inspired by the dense forest renderers
shown in "The Next Generation Of Open Worlds" (PredCaliber), such as Toni Macaroni's Chlorophyll.

Two things set it apart:

- **The world is a function, not a file.** Terrain height, rivers, forest density and tree placement are computed
  from the seed by the same code on the CPU and the GPU. A whole planet costs no disk space, and a scene file
  only stores what was changed.
- **Agents are first-class users.** Everything a player or developer can do is also available over a local JSON-RPC
  API and as MCP tools: look (screenshots), move, query the terrain, edit it, place objects, attach scripts, save and
  load scenes. The in-game console, the API and MCP all run the same commands.

Honest status: this is version 0.1.0, a vertical slice. The look is stylised, not photoreal, and the engine is in
the middle of a rebuild (see [Roadmap](#roadmap)). The screenshots in this repository show the current build.

| | |
| --- | --- |
| ![Forest floor at noon](docs/images/forest_floor.jpg) | ![Meadow in the morning](docs/images/meadow.jpg) |
| ![A village built through the agent API](docs/images/village.jpg) | ![Imported glTF models](docs/images/gltf_import.jpg) |

<!-- UPDATE-AFTER-MERGE: regenerate all images with
     powershell -ExecutionPolicy Bypass -File docs\capture_screenshots.ps1
     after the lighting, vegetation, planet and performance branches are merged, and re-read the
     "Honest status" paragraph and the feature table below. -->

### How it draws that much forest

| System | Technique |
| --- | --- |
| Terrain | CDLOD quadtree, 12 levels (32 m to 65 km nodes), one shared 32 x 32 grid. Heights are evaluated in the vertex shader; CPU physics uses the same functions. |
| Vegetation streaming | 128 m tree tiles and 64 m ground-cover tiles are generated on worker threads around the camera and copied into a fixed pool of GPU slots. |
| GPU-driven culling | One compute pass tests every loaded instance against the camera and four shadow cascades, picks a level of detail and fills indirect draw arguments. |
| Level of detail | LOD0 full branches and leaf cards, LOD1 reduced, LOD2 a voxel crown, LOD3 a 12-triangle crown. |
| Far forest | Past the tree distance the forest is a canopy layer in the terrain shader, so it reaches the horizon at no per-tree cost. |
| Lighting | Four shadow cascades, a single-scattering sky baked into a lookup texture every frame, height fog, wrap lighting and translucency on foliage. |
| Also | Procedural grass, wind, water with Fresnel reflection, clouds, stars, MSAA 4x, ACES tone mapping, eye adaptation under the canopy. |

More in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/RENDERING.md](docs/RENDERING.md).

## Console commands

Press `` ` `` or `T` in the game, type a command, press Enter. `help` lists them all.

    fly | noclip | walk            movement mode
    speed <m/s>                    flying speed; speed walk|run|jump <v> for the others
    tp <x> <z> [y]                 teleport; up [metres]; pos; look <yaw> <pitch>; respawn
    time <hours>                   time of day, 0 to 24; timescale <x> runs the day cycle
    preset low|medium|high|ultra   quality preset
    set <key> <value>              change one setting; get <key>; settings
    seed <n>                       generate a different world
    spawn <mesh> [x y z]           place an object; delete <id>; entities
    flatten [r] [h]                flatten the ground at your feet; raise [r] [h]; clear [r]; undo_terrain
    census [r]                     count the vegetation around you
    script <rhai code>             run a line of script
    save <file.json>               save the scene; load <file.json>
    screenshot [path]              also: admin on|off, hud, cls, quit

Full reference with examples: [docs/PLAYING.md](docs/PLAYING.md).

## Quality presets

| Preset | Individual trees to | Shadows | MSAA | Measured at 2560 x 1440 on an RTX 4090 |
| --- | --- | --- | --- | --- |
| `low` | 1.2 km | 1024, 300 m | off | 3.7 ms (272 fps) |
| `medium` | 2 km | 2048, 500 m | 4x | 5.8 ms (172 fps) |
| `high` (default) | 3 km | 2048, 700 m | 4x | 7.6 ms (132 fps) |
| `ultra` | 5 km | 4096, 1000 m | 4x | 13.8 ms (72 fps) |

Change it with `--preset ultra`, the console command `preset ultra`, or any single value with `set`.
All values: [docs/SETTINGS.md](docs/SETTINGS.md). How the numbers were measured: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

<!-- UPDATE-AFTER-MERGE: the perf branch adds new presets and a render scale setting; update this
     table, docs/SETTINGS.md and docs/PERFORMANCE.md from src/settings.rs and fresh bench runs. -->

## Connecting an AI agent

The engine speaks the Model Context Protocol (MCP) over stdio and plain JSON over HTTP.
Start with [AGENTS.md](AGENTS.md); the full reference is [docs/AGENT_API.md](docs/AGENT_API.md).

**Claude Code.** Run `claude mcp add autbot -- C:\path\to\autbot.exe mcp`, or put this in `.mcp.json`
in your project (see `mcp.example.json`):

```json
{ "mcpServers": { "autbot": { "command": "C:\\path\\to\\autbot.exe", "args": ["mcp"] } } }
```

**Codex.** Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.autbot]
command = "C:\\path\\to\\autbot.exe"
args = ["mcp"]
```

**Any other MCP client.** Launch `autbot.exe mcp` as a stdio server. Use `["mcp", "--headless"]` if the agent
should work without a window, and `--port N` to use a port other than 7777.

**No MCP.** POST JSON to `http://127.0.0.1:7777/rpc`:

    curl -s http://127.0.0.1:7777/rpc -d "{\"method\":\"command\",\"params\":{\"line\":\"fly\"}}"

The MCP server starts the engine if it is not already running, so if you are playing in a window the agent
joins your session and you can watch it work.

## Building from source

You need the Rust toolchain (stable, 1.88 or newer) and, on Windows, the Microsoft C++ build tools.
`setup.bat` checks both and tells you exactly what to install; it installs nothing itself.

    cargo build --release
    copy target\release\autbot.exe autbot.exe

The first build downloads the crates listed in `Cargo.lock` and takes a few minutes. Shaders are embedded at
build time. Step-by-step instructions: [docs/BUILDING.md](docs/BUILDING.md).

Platform status: Windows 10/11 with the MSVC toolchain is the only platform that has been built and tested.
The code uses only cross-platform crates, so Linux and macOS may work, but nobody has verified them.

## Troubleshooting

| Problem | Try |
| --- | --- |
| The window does not open, or closes at once | Update the graphics driver. Run `autbot.exe` from a terminal to read the error. |
| Black or garbled picture | Force the other graphics backend: `set WGPU_BACKEND=dx12` (or `vulkan`), then start again. |
| "cannot bind 127.0.0.1:7777" or "API disabled" | Another copy is running. Close it, or start with `--port 7778`. |
| Too slow | `autbot.exe --preset low`, or a smaller window: `--size 1280x720`. |
| The window is larger than the screen | `play.bat` asks for 2560 x 1440. Run `autbot.exe --fullscreen` or pass `--size`. |
| The mouse is stuck in the window | Press `Esc`. |

More: [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md).

## Project layout

    src/main.rs        entry point, command line, window and input
    src/engine.rs      engine core: update loop, console commands, JSON-RPC methods
    src/renderer.rs    wgpu renderer: pipelines, passes, screenshots
    src/noise.rs       procedural world functions (mirrored in shaders/common.wgsl)
    src/terrain.rs     CDLOD quadtree selection
    src/forest.rs      vegetation tiles: streaming, placement, collision, census
    src/treegen.rs     procedural tree, bush, fern and rock meshes with LODs
    src/player.rs      first-person controller: walk, run, jump, fly, noclip
    src/scene.rs       entities, primitive meshes, glTF import
    src/script.rs      Rhai scripting API
    src/settings.rs    settings and quality presets
    src/api.rs         local HTTP JSON-RPC server and client
    src/mcp.rs         MCP stdio server
    shaders/           WGSL shaders, embedded at build time
    scenes/            scenes shipped with the engine
    examples/          tested example scenes and scripts
    docs/              documentation and docs/images
    play.bat           start the game        bench.bat    run the benchmark
    setup.bat          check your PC         install.ps1  the check itself

<!-- UPDATE-AFTER-MERGE: add the new modules (planet/universe hierarchy, procgen, lighting,
     vegetation, occlusion culling, tests, CI workflow) and any renamed launchers. -->

## Roadmap

These are planned or in progress. None of them is in this build.

- A spherical planet as the default world, with 64-bit coordinates and a floating origin, planetary gravity, and a
  Universe > Galaxy > Star system > Body hierarchy for multiple planets.
- Procedural generation as a first-class system that agents and scripts can drive directly.
- A lighting rewrite: global illumination, physically based materials, atmosphere, volumetric fog, temporal anti-aliasing.
- Rebuilt, more realistic vegetation.
- Hi-Z occlusion culling, more presets and a render scale setting.
- More agent tools, automated tests and CI, an in-game help overlay and an Esc menu.

Changes are recorded in [CHANGELOG.md](CHANGELOG.md). To contribute, read [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

No licence has been chosen yet. Until one is added, all rights are reserved by the author.

<!-- UPDATE-AFTER-MERGE: replace this section once the owner picks a licence and adds LICENSE. -->
