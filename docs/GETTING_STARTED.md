# Getting started

This page takes you from nothing to walking around the world, then shows the other ways to run the engine.
It assumes Windows 10 or 11. For other systems see [BUILDING.md](BUILDING.md).

## 1. What you need

- A PC with a graphics card that supports DirectX 12 or Vulkan, with a current driver.
  A discrete GPU from the last several years is recommended. The default `high` preset is tuned on an RTX 4090;
  use `--preset low` or `medium` on smaller cards.
- About 20 MB of disk space for the engine itself. It has no data files: the world is generated while it runs.

## 2. Get the engine

The game is a single file, `autbot.exe`, that must sit in the same folder as `play.bat`.

**Option A: a ready-made build.** Copy `autbot.exe` into the project folder.

<!-- UPDATE-AFTER-MERGE: once a GitHub release exists, say "download autbot-windows.zip from the
     Releases page and unzip it" and link it here. -->

**Option B: build it.** You need the Rust toolchain and the Microsoft C++ build tools.

1. Double-click `setup.bat`. It checks your PC and prints what is missing with the exact command to install it.
   It does not install or download anything.
2. When the check passes, open a terminal in the folder and run `setup.bat -Build`. It asks before it starts,
   then compiles the engine (a few minutes the first time) and copies `autbot.exe` next to `play.bat`.

Details and manual steps: [BUILDING.md](BUILDING.md).

## 3. Start it

Double-click `play.bat`.

A window titled "Autbot Engine" opens and you are standing in a forest clearing next to a small cabin.
The mouse is captured by the window straight away.

`play.bat` runs this command:

    autbot.exe --scene scenes\vertical_slice.json --preset high --size 2560x1440

If your screen is smaller than 2560 x 1440, start the engine yourself with a size that fits, or full screen:

    autbot.exe --scene scenes\vertical_slice.json --size 1600x900
    autbot.exe --scene scenes\vertical_slice.json --fullscreen

Running `autbot.exe` with no arguments also works: you get the bare procedural world in a 1600 x 900 window.

<!-- UPDATE-AFTER-MERGE: the audit branch adds "Play Autbot.bat", an Esc menu and a help overlay.
     Update the launcher name, the command it runs, and the description of what the player first sees. -->

## 4. Move around

| Key | Action |
| --- | --- |
| Mouse | look |
| W A S D | move |
| Shift | run |
| Space | jump |
| F | fly (Space up, Ctrl or C down, mouse wheel changes speed, Shift is 6x) |
| Esc | release the mouse; click the window to capture it again |
| F1 | HUD on / off |
| F2 | screenshot into the `screenshots` folder |
| ` or T | console |

Things to try in the first five minutes:

1. Press `F` and hold `Space` to rise above the trees. Scroll the mouse wheel up to fly faster.
2. Press `` ` ``, type `time 18.5` and press Enter for evening light. `timescale 600` makes the sun move.
3. Type `tp 920 60` to jump to a lakeside meadow, or `seed 42` for a completely different world.
4. Type `preset ultra` to draw individual trees out to 5 km (needs a strong GPU).
5. Type `help` to list every command.

![The HUD shows frame rate, position, time and streaming statistics](images/hud.jpg)

The four HUD lines are: engine version and frame rate; your position, movement mode and speed; time of day, the
distance to which individual trees are drawn, and the world size; and renderer statistics (loaded vegetation
tiles, instances, terrain nodes, draw calls).

All controls and commands: [PLAYING.md](PLAYING.md).

## 5. Other ways to run it

`autbot.exe` takes an optional mode word followed by flags.

| Command | What it does |
| --- | --- |
| `autbot.exe` | Play in a window. Also serves the agent API on `http://127.0.0.1:7777/rpc`. |
| `autbot.exe headless` | No window. The engine simulates and serves the API; it renders only when asked for a screenshot. |
| `autbot.exe mcp` | MCP server on stdin/stdout for AI clients. Starts a windowed engine if none is running on the port. Add `--headless` to start a headless one instead. |
| `autbot.exe shot --out a.png` | Render one screenshot and exit. |
| `autbot.exe bench` | Fly a fixed path for `--frames` frames and print the average frame time. |
| `autbot.exe call <method> [json]` | Send one API call to the running engine and print the result. |
| `autbot.exe help` | Print the first 60 lines of `README.md`. |

### Flags

| Flag | Default | Meaning |
| --- | --- | --- |
| `--size WxH` | `1600x900` | Window size, or image size for `shot`, `bench` and `headless`. |
| `--fullscreen` | off | Borderless full screen (window mode only). |
| `--preset NAME` | `high` values | `low`, `medium`, `high` or `ultra`. See [SETTINGS.md](SETTINGS.md). |
| `--scene FILE` | none | Load a scene JSON file at start. |
| `--set key=value` | | Change one setting. Repeat the flag for more. |
| `--time HOURS` | 9.5 | Time of day, 0 to 24. |
| `--settings FILE` | `autbot_settings.json` | Settings file to read at start, if it exists. |
| `--port N` | 7777 | Port of the agent API (to serve on, or to call). |
| `--no-api` | off | Window mode only: do not start the agent API. |
| `--cam x,z,h,yaw,pitch` | spawn point | Start position: world x and z, height above the ground in metres, yaw and pitch in degrees. Above 2 m the player starts in fly mode. |
| `--out FILE` | `shot.png` | Output file for `shot`. |
| `--hud` | off | Draw the HUD in the `shot` image. |
| `--frames N` | 600 | Number of frames for `bench`. |
| `--headless` | off | With `mcp`: start the engine without a window. |

Unknown flags are ignored without a message, so check the spelling if a flag seems to do nothing.

### Order of precedence at start

Settings are applied in this order, and later steps win:

1. Built-in defaults (the `high` preset).
2. The settings file (`autbot_settings.json` in the working directory, or `--settings FILE`).
3. `--preset`.
4. `--set key=value`.
5. `--time`.
6. The `settings` block of the `--scene` file, which replaces **all** settings.

Step 6 matters: a scene saved by the engine always contains a full settings block, so
`autbot.exe --scene scenes\vertical_slice.json --preset ultra --time 18` shows the scene's own quality and time
of day (medium distances, 08:12), not ultra at 18:00. To override a scene, change the setting after loading
(`preset ultra` in the console, or `set_settings` over the API), or delete the `settings` block from the scene file.

<!-- UPDATE-AFTER-MERGE: if the scene/preset order is changed so that command-line flags win,
     rewrite this section and the matching notes in SCENES.md, SETTINGS.md and PERFORMANCE.md. -->

### Examples

    autbot.exe --preset low --size 1280x720
    autbot.exe --set tree_distance=4000 --set fov=80 --time 6.5
    autbot.exe shot --out meadow.png --size 1920x1080 --cam 0,0,60,30,-8 --time 9
    autbot.exe headless --port 7800
    autbot.exe call get_state --port 7800
    autbot.exe call command "{\"line\":\"time 18\"}"

Quoting JSON on the command line depends on the shell:

| Shell | Write |
| --- | --- |
| Command Prompt (`cmd`) | `autbot.exe call command "{\"line\":\"pos\"}"` |
| Windows PowerShell | `.\autbot.exe call command '{\"line\":\"pos\"}'` |
| Git Bash, Linux, macOS | `./autbot.exe call command '{"line":"pos"}'` |

If the JSON cannot be parsed, `call` sends empty parameters instead of reporting an error. A message such as
`params.line required` usually means the quoting was wrong.

## 6. Where files go

| File | Location |
| --- | --- |
| Screenshots from `F2` or the `screenshot` command | `screenshots\shot_<n>.png` in the working directory |
| Scenes from `save <file>` | the path you typed, relative to the working directory |
| Settings file read at start | `autbot_settings.json` in the working directory (optional, never written by the engine) |
| Log output | the terminal the engine was started from |

The working directory is the folder the engine was started in. `play.bat` switches to its own folder first.

## Next steps

- Build something: [examples/README.md](../examples/README.md).
- Connect an AI agent: [AGENT_API.md](AGENT_API.md).
- Understand what you are looking at: [ARCHITECTURE.md](ARCHITECTURE.md).
