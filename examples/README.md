# Examples

Five small examples and one small game. Each one was run against this build, uses only the public console,
API and scripting features, and needs no downloaded assets.

Run every command from the project folder, because scene files refer to models by paths relative to it.
The commands below write `autbot.exe`; after a build that is `target\release\autbot.exe`. The PowerShell scripts talk to a running engine on port 7777; pass `-Port N`
if yours uses another port.

| Example | Files | Shows |
| --- | --- | --- |
| [Village on a flattened meadow](#1-village-on-a-flattened-meadow) | `village_meadow.json`, `build_village.ps1` | Terrain query and edit, placing entities, saving a scene |
| [Day-night time-lapse](#2-day-night-time-lapse) | `day_night_timelapse.rhai`, `day_night_timelapse.json`, `install_script.ps1` | A global script |
| [Agent play-test](#3-agent-play-test) | `agent_playtest.ps1` | Driving the player and checking results |
| [glTF import](#4-gltf-import) | `gltf_import.json`, `assets/cottage.gltf`, `assets/make_cottage.ps1` | Importing a model, a hand-written scene |
| [A new planet](#5-a-new-planet) | `define_planet.ps1`, `aqua_planet.json` | Terrain recipes, `define_body`, surveying by latitude and longitude, `scatter` |
| [Crime City](#6-crime-city) | `crime-city/` | A game whose whole campaign is data: missions with branching choices, shops, factions, police, phone, side activities |

## 1. Village on a flattened meadow

![The example village](../docs/images/village.jpg)

Six cottages around a well, six lamp posts with glowing lanterns, and a few planted trees and rocks (40 entities)
on a meadow 1.5 km east and 2.8 km south of the home planet's spawn site (x 1484, z 2825).

**Look at it.** Start the engine with the scene:

    autbot.exe --scene examples\village_meadow.json

or, in a running game, open the console and type `load examples/village_meadow.json`. The scene moves you to
the village. It contains no `settings`, so your quality level is kept.

**Build it yourself.** `build_village.ps1` is the script that produced the scene. With an engine running:

    powershell -ExecutionPolicy Bypass -File examples\build_village.ps1 -Out my_village.json

It surveys the site with `query_terrain`, flattens it with `edit_terrain`, places every object with
`spawn_entity`, and writes the scene it reads back with `get_scene`. Use `-X` and `-Z` to build somewhere else
(the script refuses a site that is under water), or `-Find` to let the engine choose the flattest open site
within 4 km of the player with `find_sites`. The script starts by removing all entities and terrain edits. Read it as a template for agent-built content: every step is one HTTP POST, and the MCP tools of the same
names take the same parameters.

## 2. Day-night time-lapse

A global script that runs a whole day every 96 seconds and dims every entity tagged `lantern` while the sun is up.

In the console:

    load examples/day_night_timelapse.json

The scene file contains only the script, so loading it keeps the entities and terrain edits that are already
there (for example the village, whose lanterns it then controls). The same can be done through the API:

    powershell -ExecutionPolicy Bypass -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai

Stop it with the same command plus `-Remove`, then type `timescale 0` to freeze the sun.

`day_night_timelapse.json` is the same script wrapped in a scene file. Regenerate it after editing the `.rhai` file:

    powershell -ExecutionPolicy Bypass -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai -ToScene examples\day_night_timelapse.json

The comments at the top of the script explain two properties of the scripting API it works around: scripts cannot
read the time of day directly, and `cmd()` should not be called every frame. See [docs/SCRIPTING.md](../docs/SCRIPTING.md).

## 3. Agent play-test

An automated test of the kind an agent runs after building something: it places the player, holds the "forward"
and "run" inputs, lets the simulation advance, and checks that the player stands on the terrain, walks about the expected distance, runs further
than it walks, leaves the ground when jumping and lands again, and that the console shows no errors. It prints `PASS` or `FAIL` per check, saves a screenshot, and exits with code 0 only if all passed.

    autbot.exe headless
    powershell -ExecutionPolicy Bypass -File examples\agent_playtest.ps1

(Use two terminals; the first command keeps running.) Options: `-Scene examples\village_meadow.json` loads a
scene first, `-Shot path.png` chooses where the screenshot goes.

It also works against a windowed engine, as long as nobody touches the movement keys while it runs.
The built-in `play_test` tool does the same kind of test in one call, with fixed time steps; see
[docs/AGENT_API.md](../docs/AGENT_API.md#worked-example-build-a-camp-and-test-it).

## 4. glTF import

![Imported cottages](../docs/images/gltf_import.jpg)

`gltf_import.json` is a short hand-written scene: one terrain edit and a few entities whose `mesh` is the path
of a model file. It contains `"universe": {}`, which selects the default star system and tells the engine that
the coordinates are planet coordinates.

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

## 5. A new planet

![The planet Aqua from orbit](../docs/images/custom_planet.jpg)

`define_planet.ps1` adds an ocean planet called Aqua to the star system, with its own terrain recipe (broad
swells below sea level, a mask that says where islands may rise, ridged peaks, hills, ground detail) and a small
moon. It then surveys the planet on a grid of latitudes and longitudes, moves the player there, finds a flat
site, scatters boulders by rule and saves the scene.

    autbot.exe headless
    powershell -ExecutionPolicy Bypass -File examples\define_planet.ps1

Output of the run that produced `aqua_planet.json`:

    defined Aqua: radius 150 km, gravity 6 m/s2, sea level 0 m
    survey: 945 points, 42 % land, highest 838 m

`-Shots folder` also saves pictures from orbit and from the ground. Visit the result:

    autbot.exe --scene examples\aqua_planet.json

and try `orbit`, `goto Pebble` and `goto Terra` in the console. The recipe is explained line by line in
[docs/PROCGEN.md](../docs/PROCGEN.md#worked-example-the-planet-aqua).

## 6. Crime City

A small open-world crime game made only of JSON: `crime-city/missions/*.json` (six missions: Ruth asks for help at
the diner, you help the driver and outrun the triads, or walk away and find other work; both roads meet at the
garage; two side jobs) and `crime-city/gameplay/definitions.json` (items, a gun store and a fence, factions,
crimes and the police, weapons, interactions, phone contacts, two properties, a street race, a delivery and a
hunt). Nothing in it is compiled into the engine.

    autbot.exe --game examples\crime-city

Walk to the diner marker to start the first mission; press `1`-`4` to answer in dialogue and `Backspace` to try a
failed mission again. With the engine running,
open http://127.0.0.1:7777/missions/editor to see and edit the missions as graphs; saved changes take effect at
once. As an agent: `list_missions`, `simulate_player {campaign: true}` (plays every branch of every mission),
`start_mission {id: "meet_the_contact", autoplay: true}`. See [docs/MISSIONS.md](../docs/MISSIONS.md).
