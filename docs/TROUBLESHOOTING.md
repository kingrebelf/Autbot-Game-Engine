# Troubleshooting

Start by running the engine from a terminal rather than by double-clicking, so you can read what it prints:

    cd path\to\AutbotEngine
    autbot.exe

For more detail, set `RUST_LOG=debug` first (`set RUST_LOG=debug` in cmd, `$env:RUST_LOG='debug'` in PowerShell).

<!-- UPDATE-AFTER-MERGE: the audit branch renames the launcher ("Play Autbot.bat") and adds an Esc
     menu and a help overlay; re-check the "Starting" and "Playing" entries. Re-test every entry
     marked "current behaviour" below: several are engine quirks that the audit may have fixed. -->

## Starting

| Symptom | Cause and fix |
| --- | --- |
| `'autbot.exe' is not recognized` when running `play.bat` or `bench.bat` | The scripts expect `autbot.exe` in the project folder. Download a build into it, or build and copy: `cargo build --release`, then `copy target\release\autbot.exe autbot.exe`. `setup.bat -Build` does both. |
| The window never appears, or the program exits at once | Run it from a terminal and read the last lines. The usual cause is a graphics driver without Vulkan or DirectX 12 support: update the driver. |
| A message about `INDIRECT_FIRST_INSTANCE` | The GPU or driver lacks a feature the renderer depends on. Update the driver; try `set WGPU_BACKEND=dx12`. Very old or software-only adapters cannot run the engine. |
| No suitable graphics adapter found | Remote-desktop sessions and virtual machines without GPU pass-through often expose no usable adapter. Run on the machine itself. |
| The window is larger than the screen | `play.bat` requests 2560 x 1440. Run `autbot.exe --size 1600x900` or `autbot.exe --fullscreen` instead, or edit the size in `play.bat`. |
| Black, flickering or garbled picture | Force the other backend and start again: `set WGPU_BACKEND=dx12` or `set WGPU_BACKEND=vulkan` (PowerShell: `$env:WGPU_BACKEND='dx12'`). The chosen adapter and backend are printed at start. |
| The laptop uses the integrated GPU | The engine asks Windows for the high-performance adapter. If it still picks the integrated one, set the preference for `autbot.exe` in Windows Settings > System > Display > Graphics. |
| `cannot bind 127.0.0.1:7777`, "API disabled" | Another copy of the engine (or another program) is using the port. The game still runs, but agents cannot connect to this copy. Close the other copy or start with `--port 7778`. |
| A flag seems to do nothing | Unknown or misspelled flags are ignored without a message. Check the spelling against [GETTING_STARTED.md](GETTING_STARTED.md). |
| `--preset`, `--time` or `--set` has no effect together with `--scene` | Current behaviour: a scene's `settings` block replaces all settings, including those from the command line. Remove the `settings` block from the scene, or change the values after start with the console or `set_settings`. |

## Playing

| Symptom | Cause and fix |
| --- | --- |
| The mouse is trapped in the window | Press `Esc` to release it. Click the window to take it back. |
| Keys do nothing | The console is open (keys go to the command line): press `Esc`. Or the window lost focus: click it. |
| Low frame rate | `preset low` or `preset medium` in the console, or start with `--preset low --size 1280x720`. Then `set shadow_distance 200` and `set grass_distance 0`. See [PERFORMANCE.md](PERFORMANCE.md). |
| `set msaa 0` changes nothing | Current behaviour: multisampling is fixed when the engine starts. Use `--set msaa=0` on the command line (or the `low` preset at start). |
| `fly`, `tp` and similar commands answer `admin commands are disabled` | Admin mode is off. `admin on` turns it back on. |
| Trees are missing for a moment after a teleport | Vegetation is generated around the camera when you arrive; it takes a fraction of a second. |
| Thin straight lines without trees, seen from the air | A known placement flaw (see [WORLD_GENERATION.md](WORLD_GENERATION.md#known-placement-flaw)). |
| Mid-distance trees look blocky | That is the voxel level of detail of the current renderer. Raise `lod1` (for example `set lod1 600`) to push it further away, at a cost in frame time. |
| Night is not dark | Current behaviour: exposure is raised at night so the world stays visible. |
| I am stuck, underground or lost | `respawn` returns you to the start. `up 50` lifts you 50 m. `noclip` (key `N`) flies through anything. |
| Settings are back to default after a restart | Settings are only stored in scene files and in the file given with `--settings`. Save a scene (`save my.json`) and start with `--scene my.json`. |

## Scenes and files

| Symptom | Cause and fix |
| --- | --- |
| `save` or `save_scene` fails with a path error | The folder must already exist; the engine does not create it for scenes. (It does for screenshots.) |
| A scene fails to load with `missing field _pad0` | Current behaviour: every entry in `terrain_edits` needs `"_pad0": 0, "_pad1": 0`. See [SCENES.md](SCENES.md). |
| After loading a scene the quality changed | The scene's `settings` block replaced yours. A block that lists only some settings resets the others to their defaults. |
| A glTF model does not appear | Paths are relative to the folder the engine was started from, not to the scene file. Check `console_log` (or the console) for the import error. Only triangle meshes with positions are read; textures, skins and animations are ignored. |
| A model is grey | The importer uses vertex colours and each material's base colour factor. A model that relies on textures has neither. |
| A model is huge, tiny or lying on its side | Set `scale` and `rotation` on the entity. The engine's units are metres and +Y is up. |

## Scripts

| Symptom | Cause and fix |
| --- | --- |
| Nothing happens | Script errors do not stop the engine. Read them in the console or with `console_log`. |
| A `Function not found` error naming `set_pos`, `set_color` or similar with `i64` arguments | Coordinates, angles and colours must be floats: write `3.0`, not `3`. |
| A script that calls `spawn(...)` does not compile | `spawn` is a reserved word in Rhai. Use `cmd("spawn cube 10 60 20")`. |
| The console fills with repeated lines | Every `cmd()` call prints its result. Do not call `cmd()` from `update` on every frame. |

More in [SCRIPTING.md](SCRIPTING.md).

## Agents and the API

| Symptom | Cause and fix |
| --- | --- |
| The MCP client lists no tools | Check the path to `autbot.exe` in the client's configuration; backslashes must be doubled in JSON. Test by hand: `autbot.exe mcp` should start and wait for input. |
| The agent's engine has no window | With `mcp --headless` that is intended. Without it, the MCP server opens a window unless an engine is already running on the port, in which case it joins that one. |
| `autbot.exe call ...` prints a connection error | No engine is listening on that port. Start one, or pass the same `--port` to both. Check with `curl http://127.0.0.1:7777/health`. |
| `call` ignores the parameters | The JSON did not parse and was replaced by `{}` without a message. Quote it for your shell: cmd `"{\"line\":\"pos\"}"`, PowerShell `'{\"line\":\"pos\"}'`, Git Bash `'{"line":"pos"}'`. |
| `set_input` has no effect in a window | The window's own keyboard handling overwrites it every frame while the window has focus. Use headless mode for scripted input. |
| `delete_entity` reports success for an id that does not exist | Current behaviour: the result text is `no entity <id>`. Check the text, or list entities first. |
| `set_settings` returned an error but something changed | Keys are applied in order; those before the bad key have already been set. Send the corrected request again. |
| Screenshots show the old place | Pass `x`, `z` (and `yaw`, `pitch`) in the `screenshot` call itself, or call `set_camera` first. The call waits for streaming before it renders. |
| Can anyone on my network control the engine? | No. The server listens on `127.0.0.1` only. Any program on your own PC can, though; start with `--no-api` to turn the server off. |

Reference: [AGENT_API.md](AGENT_API.md).

## Building

| Symptom | Cause and fix |
| --- | --- |
| `cargo` is not recognized | Rust is not installed, or the terminal was opened before installing it. Run `setup.bat` and open a new terminal. In Git Bash: `export PATH="$HOME/.cargo/bin:$PATH"`. |
| `linker 'link.exe' not found` | The Microsoft C++ build tools are missing. Install "Build Tools for Visual Studio" with the workload **Desktop development with C++**. |
| A crate needs a newer `rustc` | `rustup update stable`. Version 1.88 or newer is required. |
| The build fails downloading crates | The first build needs internet access to crates.io. Later builds work offline. |
| `Access is denied` writing `autbot.exe` | The engine is still running and Windows locks the file. Close it first. |

More in [BUILDING.md](BUILDING.md).

## Reporting a problem

Include: what you ran, the complete terminal output (it names the GPU, backend and driver), your Windows version,
and a screenshot if the problem is visual (`F2`, or `autbot.exe shot --out problem.png`). See
[CONTRIBUTING.md](../CONTRIBUTING.md).
