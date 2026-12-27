# Troubleshooting

Start by running the engine from a terminal rather than by double-clicking, so you can read what it prints:

    cd path\to\Autbot-Game-Engine
    target\release\autbot.exe

For more detail, set `RUST_LOG=debug` first (`set RUST_LOG=debug` in cmd, `$env:RUST_LOG='debug'` in PowerShell).
If the engine stopped unexpectedly, the reason is in `autbot_crash.log` in the folder it was started from.

Most internal errors do not stop it. An error in one part (traffic, scripts, audio...) or in one tool call is caught,
written to `autbot_faults.log` and reported in the console; the frame goes on. A part that fails five times is switched
off until the next scene load, and at the first failure the game is saved to the slot `recovered` (`load_game
{slot: "recovered"}`). `get_state` lists the parts and their errors under `faults`. Please report them: they are bugs.

## Contents

- [Known problems](#known-problems)
- [Starting](#starting)
- [Playing](#playing)
- [Scenes and files](#scenes-and-files)
- [Scripts](#scripts)
- [Agents and the API](#agents-and-the-api)
- [Building](#building)
- [Reporting a problem](#reporting-a-problem)

## Known problems

Faults of this build that were found while writing the documentation. Each was reproduced unless it says otherwise.

| Problem | What to do |
| --- | --- |
| **The engine stops when you leave Terra with a very large tree distance.** With the `extreme` preset, `goto Selene` stops the engine; on Rust, switching to `ultra` or `extreme` does. The log shows a graphics validation error about a buffer binding larger than 2 GB. Smaller bodies need more vegetation tile slots for the same distance, and the pool is not capped. | Switch to `high` (or lower) before `goto` another body, and do not raise `tree_distance` there. Starting on `ultra` and visiting all three bodies worked in testing; `high` always did. |
| **`set_settings {"preset": "extreme"}` is refused** with a message that lists only low, medium, high and ultra. | Use the console command: `preset extreme`, or `command {"line": "preset extreme"}`, or start with `--preset extreme`. |
| **`emit(name, data)` in a script loses object maps:** `emit("x", #{a: 1})` arrives in `poll_events` with `data: null`. | Pass a string or a number. |
| **`remove_body` leaves the removed body's entities in the scene.** | Delete them first, for example `delete_entities {"filter": {}, "all": true}` while on that body, or by tag. |
| **The FPS shown on a `screenshot` taken with `hud: true`** is measured over a few warm-up frames and is much lower than the real frame rate. | Use `profile` or `bench` for numbers. |
| **Faint grey sky on the night side of Selene**, which has no atmosphere and should have a black sky. Seen once in a screenshot; not investigated. | None needed; cosmetic. |
| **More than 4,096 entities:** the scene accepts up to 20,000 but only the first 4,096 are drawn. | Use vegetation or `scatter` with fewer, larger pieces; keep entity counts in the low thousands. |

The engine's hardening review of open issues is in [HARDENING.md](HARDENING.md); the feature-gap audit is [AUDIT.md](AUDIT.md).

## Starting

| Symptom | Cause and fix |
| --- | --- |
| `Play Autbot.bat` says Rust or cargo is missing | There is no `autbot.exe` yet and it cannot build one. Run `setup.bat` to see what to install, or put a ready-made `autbot.exe` in the folder. See [BUILDING.md](BUILDING.md). |
| The window never appears, or the program exits at once | Run it from a terminal and read the last lines, and `autbot_crash.log`. The usual cause is a graphics driver without Vulkan or DirectX 12 support: update the driver. |
| A message about `INDIRECT_FIRST_INSTANCE` | The GPU or driver lacks a feature the renderer depends on. Update the driver; try `set WGPU_BACKEND=dx12`. Very old or software-only adapters cannot run the engine. |
| "The graphics card was lost" and the engine ends | The driver took the card away: a driver update, a reset after another program or the engine kept the card busy too long, or no video memory left (the message says which). `autbot_crash.log` has the reason, where the camera was, and on NVIDIA cards the memory in use and the load just after. On Windows, the Event Viewer (System, source `nvlddmkm`) shows a reset too. If it comes back at the same place, please report it with that file. |
| No suitable graphics adapter found | Remote-desktop sessions and virtual machines without GPU pass-through often expose no usable adapter. Run on the machine itself. |
| It starts fullscreen and I want a window | Press `F11`, or use the `Esc` menu, or start with `--windowed`. The choice is remembered. |
| Black, flickering or garbled picture | Force the other backend and start again: `set WGPU_BACKEND=dx12` or `set WGPU_BACKEND=vulkan` (PowerShell: `$env:WGPU_BACKEND='dx12'`). The console command `version` shows the adapter and backend in use. |
| The laptop uses the integrated GPU | The engine asks Windows for the high-performance adapter. If it still picks the integrated one, set the preference for `autbot.exe` in Windows Settings > System > Display > Graphics. |
| The game says the agent API is on another port | Port 7777 was busy (usually another copy of the engine), so this copy took the next free one. Pass that port to `autbot call --port N`, or close the other copy. |
| `unknown option '--something'` | Options are checked. See `autbot.exe help` or [GETTING_STARTED.md](GETTING_STARTED.md#options). |
| My settings are odd after experiments | Delete `autbot_settings.json` to return to the defaults (the next start is then fullscreen with automatic quality when you use the launcher). |

## Playing

| Symptom | Cause and fix |
| --- | --- |
| I forgot the keys | `F1` or `H`. |
| The mouse is trapped in the window | Press `Esc` (opens the menu and releases the mouse). |
| Keys do nothing | The console is open (keys go to the command line): press `Esc`. Or the window lost focus: click it. |
| Low frame rate | `Esc` menu > Quality, or `preset low`. Then `set render_scale 0.75`. See [PERFORMANCE.md](PERFORMANCE.md#making-it-faster). |
| The frame rate is stuck at 60 (or your monitor's rate) | VSync is on. Turn it off in the `Esc` menu and restart. |
| `set msaa 1` changes nothing | Anti-aliasing samples are fixed when the engine starts. The value is saved and used at the next start. |
| `fly`, `tp` and similar commands answer `admin commands are disabled` | Admin mode is off. `admin on` turns it back on. |
| Trees are missing for a moment after a teleport | Vegetation is generated around the camera when you arrive; it takes a moment. |
| The image is soft, or thin things leave faint trails when moving fast | Temporal anti-aliasing. Raise `sharpen`, or `set taa false` (edges then flicker more). |
| The image takes a moment to get brighter or darker | Automatic exposure adapting, like an eye. `set exposure_speed 5` makes it faster. |
| I am stuck, underground or lost in space | `respawn` returns you to the start. `goto Terra` brings you home from anywhere. `up 50` lifts you 50 m. `noclip` (key `N`) flies through anything. |
| I fell out of orbit / cannot steer in orbit | In orbit the keys are thrusters. `fly` gives normal control back. |
| The engine closed when I went to the moon | See [Known problems](#known-problems): use the `high` preset before `goto`. |

## Scenes and files

| Symptom | Cause and fix |
| --- | --- |
| After loading a scene the quality changed | The scene's `settings` replaced yours (when loaded while running). Choose the quality again, or remove `settings` from the scene. See [SCENES.md](SCENES.md#settings). |
| After loading a scene, things from before are still there | The scene has no `universe`, so it only replaced the sections it contains. Add `"universe": {}` to make it a whole world. See [SCENES.md](SCENES.md#loading-rules). |
| Buildings of an old scene are at a different height than the numbers in the file | A scene without `universe` is treated as a flat-world scene and re-based onto the planet. Add `"universe": {}` to use the numbers as written. |
| A hand-written scene puts everything in the wrong place | Positions are in the site frame of a body: metres east and south of its spawn site, and heights above its datum radius. Use `query_terrain` for heights or `snap_to_ground`. |
| A path is refused | Scenes must end in `.json`, images in `.png` or `.jpg`; network paths are not allowed. |
| A glTF model does not appear | Paths are relative to the folder the engine was started from, not to the scene file. Read the `warnings` of `load_scene`, or the console. Only triangle meshes are imported. |
| A model is grey | The importer uses vertex colours and each material's base colour. Textures are not imported. |
| A model is huge, tiny or lying on its side | Set `scale` and `rotation` on the entity. The engine's units are metres and +Y is up. |

## Scripts

| Symptom | Cause and fix |
| --- | --- |
| Nothing happens | Script errors do not stop the engine. Read them with `list_scripts`, `console_log` or in the console. |
| A `Function not found` error naming `set_pos`, `set_color` or similar with `i64` arguments | Coordinates, angles and colours must be floats: write `3.0`, not `3`. |
| `set_script` or `spawn_entity` is refused | The script does not compile; the error says where. Check code first with `lint_script`. |
| The console fills with repeated lines | Every `cmd()` call prints its result. Do not call `cmd()` from `update` on every frame. |
| An event raised with `emit` has no data | See [Known problems](#known-problems). |

More in [SCRIPTING.md](SCRIPTING.md).

## Agents and the API

| Symptom | Cause and fix |
| --- | --- |
| The MCP client lists no tools | Check the path to `autbot.exe` in the client's configuration; backslashes must be doubled in JSON. Test by hand: `autbot.exe mcp` should start and wait for input. |
| The agent's engine has no window | With `mcp --headless` that is intended. Without it, the MCP server opens a window unless an engine is already running on the port, in which case it joins that one. |
| `autbot.exe call ...` prints a connection error | No engine is listening on that port. Start one, or pass the same `--port` to both. Check with `curl http://127.0.0.1:7777/health`. |
| `call` reports a JSON error | Quote the JSON for your shell: cmd `"{\"line\":\"pos\"}"`, PowerShell `'{\"line\":\"pos\"}'`, Git Bash `'{"line":"pos"}'`. |
| `unknown parameter` or `unknown method` | Names are checked; the message suggests the closest match and shows the tool's usage. `describe_tool {"name": ...}` gives the full schema. |
| HTTP 403 | The request carried an `Origin` header (it came from a web page). Call the API from a program, not from a browser page. |
| `set_input` seems to stop working in a window | While a person holds a movement key, the keyboard wins. Use headless mode, or `step` and `play_test`, for scripted input. |
| Screenshots show the old place | Pass the position in the `screenshot` call itself (`x`, `z` or `body`, `lat`, `lon`, `alt`). The call waits for streaming before it renders. |
| A screenshot from orbit is black | You are over the night side. Pass `time_of_day`, or another longitude. |
| Can anyone on my network control the engine? | No. The server listens on `127.0.0.1` only. Any program on your own PC can, though; start with `--no-api` to turn the server off. |

Guide: [AGENT_API.md](AGENT_API.md).

## Building

| Symptom | Cause and fix |
| --- | --- |
| `cargo` is not recognized | Rust is not installed, or the terminal was opened before installing it. Run `setup.bat` and open a new terminal. In Git Bash: `export PATH="$HOME/.cargo/bin:$PATH"`. |
| `linker 'link.exe' not found` | The Microsoft C++ build tools are missing. Install "Build Tools for Visual Studio" with the workload **Desktop development with C++**. |
| A crate needs a newer `rustc` | `rustup update stable`. Version 1.88 or newer is required. |
| The build fails downloading crates | The first build needs internet access to crates.io. Later builds work offline. |
| `Access is denied` writing `autbot.exe` | The engine is still running and Windows locks the file. Close it first. |
| The test for `docs/tools-reference.md` fails | A tool changed. Regenerate the file: `target\release\autbot.exe tools --markdown > docs\tools-reference.md`. |

More in [BUILDING.md](BUILDING.md).

## Reporting a problem

Include: what you ran, the complete terminal output (it names the GPU, backend and driver), `autbot_crash.log`
if there is one, your Windows version, and a screenshot if the problem is visual (`F2`, or
`autbot.exe shot --out problem.png`). See [CONTRIBUTING.md](../CONTRIBUTING.md).
