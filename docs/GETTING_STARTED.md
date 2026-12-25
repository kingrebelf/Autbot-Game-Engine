# Getting started

This page takes you from nothing to walking around the planet, then shows the other ways to run the engine.
It assumes Windows 10 or 11. For other systems see [BUILDING.md](BUILDING.md).

## Contents

- [1. What you need](#1-what-you-need)
- [2. Get it](#2-get-it)
- [3. Start it](#3-start-it)
- [4. Move around](#4-move-around)
- [5. A ten-minute tour](#5-a-ten-minute-tour)
- [6. Other ways to run it](#6-other-ways-to-run-it)
- [7. Where files go](#7-where-files-go)
- [Next steps](#next-steps)

## 1. What you need

- A PC with a graphics card that supports DirectX 12 or Vulkan, with a current driver. A dedicated graphics card
  is recommended; on integrated graphics the engine starts on a lower quality level.
- To build from source: the Rust tools and the Microsoft C++ build tools (`setup.bat` checks for them).
- No data files and no internet connection: the world, the models and the textures are generated when the
  engine starts.

## 2. Get it

    git clone https://github.com/kingrebelf/Autbot-Game-Engine.git

or download the repository as a zip file and unpack it. (The repository is private at the time of writing, so
you need access to it.)

The game is a single program, `autbot.exe`. If you were given a ready-made `autbot.exe`, put it in the folder
next to `Play Autbot.bat`. Otherwise the launcher builds it in the next step.

## 3. Start it

Double-click **`Play Autbot.bat`**.

- **If there is no `autbot.exe` yet**, the launcher builds one with `cargo build --release`. That takes a few
  minutes the first time. If the Rust tools are missing it tells you; double-click `setup.bat` to see exactly
  what to install (`setup.bat` only checks, it installs nothing; `setup.bat -Build` checks and then builds after
  you confirm). Manual steps are in [BUILDING.md](BUILDING.md).
- **The first start is fullscreen**, with the quality level picked for your graphics card (`--preset auto`:
  `high` on a dedicated card, `medium` on integrated graphics, `low` otherwise).
- A screen with the controls appears. Press any key, and you are standing in a forest clearing next to a small
  cabin (the scene `scenes\vertical_slice.json`).

![The clearing you start in](images/camp.jpg)

What you change in the menu is remembered in `autbot_settings.json`; from the second start on the launcher uses
those choices instead of fullscreen and `auto`. Delete the file to start fresh. `play.bat` does the same as
`Play Autbot.bat`.

## 4. Move around

| Key | Action |
| --- | --- |
| Mouse | look |
| `W` `A` `S` `D` | move |
| `Shift` | run (flying: 6x speed) |
| `Space` | jump (flying: up) |
| `Ctrl` or `C` | flying: down |
| Mouse wheel | flying speed |
| `F` | fly on / off |
| `N` | noclip on / off |
| `F1` | Autbot Studio, the visual editor (see [STUDIO.md](STUDIO.md)) |
| `H` | the controls screen |
| `Esc` | menu: quality, resolution, fullscreen, time of day, field of view, quit |
| `F2` | screenshot into the `screenshots` folder |
| `F3` | statistics display (HUD) on / off |
| `F11` | fullscreen on / off |
| `` ` `` or `T` | console |

![The HUD shows frame rate, position and streaming statistics](images/hud.jpg)

## 5. A ten-minute tour

1. **Walk** into the forest. Trunks and rocks are solid; you can swim.
2. **Fly:** press `F`, hold `Space` to rise above the trees, scroll the mouse wheel up to go faster.
3. **Evening light:** press `` ` ``, type `time 17.5` and press Enter. `timescale 600` makes the sun move;
   `timescale 0` stops it.
4. **Go to orbit:** look up and hold `Space` and `Shift`. After about 30 seconds you are 60 km up and the sky is
   black. Or type `orbit` in the console to be placed on a circular orbit 80 km up. `fly` gives you back control.
5. **Visit the moon:** type `goto Selene`. Jump. Then `goto Rust` for the desert planet and `goto Terra` to come home.
6. **Go somewhere else on the planet:** `tp ll 45 10` (latitude, longitude), or `tp 1484 2825` (metres east and
   south of the start).
7. **A different world:** `seed 42`.
8. **Come back:** `respawn`.
9. Type `help` for every command, or see [PLAYING.md](PLAYING.md).

![Low orbit over Terra](images/low_orbit.jpg)

## 6. Other ways to run it

Open a terminal in the folder. After a build the program is `target\release\autbot.exe`; the examples below
write `autbot.exe`.

| Command | What it does |
| --- | --- |
| `autbot.exe` or `autbot.exe play` | Play in a window. Also serves the agent API on `http://127.0.0.1:7777/rpc`. |
| `autbot.exe headless` | No window. The engine simulates and serves the API; it renders only when asked. |
| `autbot.exe mcp` | MCP server on stdin/stdout for AI clients. Starts an engine if none is running on the port; with `--headless` a windowless one. Other options are passed on to that engine. |
| `autbot.exe call <tool> [json]` | Call one tool on the running engine and print the result. |
| `autbot.exe tools` | List every agent tool as JSON; `--markdown` prints the reference in [tools-reference.md](tools-reference.md). |
| `autbot.exe shot --out a.png` | Render one screenshot and exit. |
| `autbot.exe steady --views "..."` | Measure flicker and blur in motion. See [RENDERING.md](RENDERING.md#measuring-a-steady-picture). |
| `autbot.exe bench` | Fly a fixed path and print frame times. See [PERFORMANCE.md](PERFORMANCE.md). |
| `autbot.exe help` | Commands and options. |
| `autbot.exe version` | Prints `autbot 0.1.0`. |

### Options

| Option | Default | Meaning |
| --- | --- | --- |
| `--scene FILE.json` | none | Scene to load at start. |
| `--preset NAME` | `high` values | `low`, `medium`, `high`, `ultra`, `extreme` or `auto`. See [SETTINGS.md](SETTINGS.md). |
| `--size WxH` | `1600x900` | Window size, or image size for `shot`, `bench` and `headless`. |
| `--fullscreen` | off | Borderless fullscreen at the desktop resolution. |
| `--windowed` | | Start in a window even if fullscreen was saved. |
| `--port N` | 7777 | Port of the agent API (to serve on, or to call). When playing, a busy port falls back to the next free one of the following 20, and the game says which. |
| `--no-api` | off | Do not start the agent API. |
| `--set key=value` | | Change one setting. Repeat for more. |
| `--time HOURS` | 9.5 | Time of day, 0 to 24. |
| `--settings FILE.json` | `autbot_settings.json` | Settings file to use. |
| `--no-help` | off | Do not show the controls screen at start. |
| `--out FILE.png` | `shot.png` | `shot`: output file. `bench`: also save the last frame. |
| `--cam x,z,height,yaw,pitch` | spawn point | `shot`: camera position in metres east and south of the spawn site, height above the ground, and direction in degrees. |
| `--hud` | off | `shot`: draw the HUD into the image. |
| `--frames N`, `--path cruise\|fastfly\|walk\|dig`, `--speed M/S` | | `bench` only. |
| `--views "x,z,height,yaw,pitch;..."` | | `bench`: measure each place in turn instead of flying the path. See [PERFORMANCE.md](PERFORMANCE.md#the-benchmark). |

An unknown option is an error: the engine prints `unknown option '--bogus'` and does not start.

Which setting wins when several sources set it is described in
[SETTINGS.md](SETTINGS.md#what-is-saved-and-what-wins-at-start-up). In short: command-line options beat the
player's saved choices, which beat the scene.

### Examples

    autbot.exe --preset low --size 1280x720
    autbot.exe --scene examples\village_meadow.json --time 15
    autbot.exe --set tree_distance=3000 --set fov=80 --time 6.5
    autbot.exe shot --out meadow.png --size 1920x1080 --cam 2972,-1355,2,180,-5 --time 10
    autbot.exe headless --port 7800
    autbot.exe call get_state --port 7800
    autbot.exe call command "{\"line\":\"time 18\"}"

Quoting JSON on the command line depends on the shell:

| Shell | Write |
| --- | --- |
| Command Prompt (`cmd`) | `autbot.exe call command "{\"line\":\"pos\"}"` |
| Windows PowerShell | `.\autbot.exe call command '{\"line\":\"pos\"}'` |
| Git Bash, Linux, macOS | `./autbot.exe call command '{"line":"pos"}'` |

If the JSON cannot be parsed, `call` says so and exits with an error.

## 7. Where files go

| File | Location |
| --- | --- |
| `autbot_settings.json` | The working directory. Your quality, display and window choices; written when you change them in the menu or the console. |
| Screenshots from `F2` or the `screenshot` command | `screenshots\` in the working directory |
| Scenes from `save <file>` | the path you typed, relative to the working directory |
| `autbot_crash.log` | The working directory; written if the engine stops unexpectedly. |
| `autbot_faults.log` | The working directory; internal errors the engine survived (see [TROUBLESHOOTING.md](TROUBLESHOOTING.md)). |
| Log output | the terminal the engine was started from |

The working directory is the folder the engine was started in. The launchers switch to their own folder first.

## Next steps

- Everything you can do as a player: [PLAYING.md](PLAYING.md).
- How the star system works: [UNIVERSE.md](UNIVERSE.md).
- Build something: [examples/README.md](../examples/README.md).
- Connect an AI agent: [AGENT_API.md](AGENT_API.md).
- Something does not work: [TROUBLESHOOTING.md](TROUBLESHOOTING.md).
