# Examples

Four small, tested examples. Each one runs against the engine as it is today, uses only the public console,
API and scripting features, and needs no downloaded assets.

Run every command from the project folder (the one that contains `autbot.exe`), because scene files refer to
models by paths relative to it. The PowerShell scripts talk to a running engine on port 7777; pass `-Port N`
if yours uses another port.

<!-- UPDATE-AFTER-MERGE: positions (920, 20 and the height 58.1) are for the flat 80 km world with
     seed 1337. When the planet branch lands, re-run build_village.ps1 at a new site, regenerate
     village_meadow.json and gltf_import.json, re-run agent_playtest.ps1, and re-capture the images. -->

| Example | Files | Shows |
| --- | --- | --- |
| [Village on a flattened meadow](#1-village-on-a-flattened-meadow) | `village_meadow.json`, `build_village.ps1` | Terrain query and edit, placing entities, saving a scene |
| [Day-night time-lapse](#2-day-night-time-lapse) | `day_night_timelapse.rhai`, `day_night_timelapse.json`, `install_script.ps1` | A global script |
| [Agent play-test](#3-agent-play-test) | `agent_playtest.ps1` | Driving the player and checking results |
| [glTF import](#4-gltf-import) | `gltf_import.json`, `assets/cottage.gltf`, `assets/make_cottage.ps1` | Importing a model, a hand-written scene |

## 1. Village on a flattened meadow

![The example village](../docs/images/village.jpg)

Six cottages around a well, six lamp posts with glowing lanterns, and a few planted trees and rocks (40 entities)
on a lakeside meadow at x 920, z 20.

**Look at it.** Start the engine with the scene:

    autbot.exe --scene examples\village_meadow.json

or, in a running game, open the console and type `load examples/village_meadow.json`. The scene moves you to
the village. It contains no `settings` block, so your quality preset is kept.

**Build it yourself.** `build_village.ps1` is the script that produced the scene. With an engine running:

    powershell -ExecutionPolicy Bypass -File examples\build_village.ps1 -Out my_village.json

It surveys the site with `query_terrain`, flattens it with `edit_terrain`, places every object with `spawn`,
and saves with `save_scene`. Use `-X` and `-Z` to build somewhere else; the script refuses a site that is under
water. Read it as a template for agent-built content: every step is one HTTP POST, and the MCP tools of the same
names take the same parameters.

## 2. Day-night time-lapse

A global script that runs a whole day every 96 seconds and dims every entity tagged `lantern` while the sun is up.

In the console:

    load examples/day_night_timelapse.json

Loading a scene replaces the current entities and terrain edits. To add the script to what is already there
(for example the village, whose lanterns it then controls), install it through the API instead:

    powershell -ExecutionPolicy Bypass -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai

Stop it with the same command plus `-Remove`, then type `timescale 0` to freeze the sun.

`day_night_timelapse.json` is the same script wrapped in a scene file. Regenerate it after editing the `.rhai` file:

    powershell -ExecutionPolicy Bypass -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai -ToScene examples\day_night_timelapse.json

The comments at the top of the script explain two limits of the scripting API it works around: scripts cannot
read the time of day directly, and `cmd()` should not be called every frame. See [docs/SCRIPTING.md](../docs/SCRIPTING.md).

## 3. Agent play-test

An automated test of the kind an agent runs after building something: it places the player, holds the "forward"
and "run" inputs, lets the simulation advance, and checks that the player stands on the terrain, walks about the expected distance, runs further
than it walks, leaves the ground when jumping and lands again, and that the console shows no errors. It prints `PASS` or `FAIL` per check, saves a screenshot, and exits with code 0 only if all passed.

    autbot.exe headless
    powershell -ExecutionPolicy Bypass -File examples\agent_playtest.ps1

(Use two terminals; the first command keeps running.) Options: `-Scene examples\village_meadow.json` loads a
scene first, `-Shot path.png` chooses where the screenshot goes.

Run it against a headless engine. In a window, the window's own keyboard handling overrides the scripted input
while the window has focus.

## 4. glTF import

![Imported cottages](../docs/images/gltf_import.jpg)

`gltf_import.json` is a short hand-written scene: one terrain edit and a few entities whose `mesh` is the path
of a model file.

    autbot.exe --scene examples\gltf_import.json

The model, `assets/cottage.gltf` (82 triangles, three materials), was not drawn in a modelling program:
`assets/make_cottage.ps1` writes it from code. Regenerate it with:

    powershell -ExecutionPolicy Bypass -File examples\assets\make_cottage.ps1

Things the example demonstrates about the importer:

- The path is relative to the folder the engine was started from.
- Each material's base colour is used; the entity's `color` multiplies it, so one model gives differently
  tinted houses.
- Textures are ignored.
- With `snap_to_ground`, a model whose origin is at its floor stands on the terrain at `position[1] = 0`.

The scene format is described in [docs/SCENES.md](../docs/SCENES.md).
