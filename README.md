# Autbot Engine

An open-world game engine that people can play and AI agents can build in.

The world is a small star system: a forested planet 640 km across with mountains, rivers and seas, a cratered
moon and a desert planet. You can walk through the forest, fly up until the horizon curves, orbit, and land on
the moon. Nothing is stored on disk: terrain, trees and whole planets are generated from a seed while you move.

![Autumn woods under fair-weather clouds](docs/images/hero.jpg)

| | |
| --- | --- |
| ![Fallen leaves on the forest floor at noon](docs/images/forest_floor.jpg) | ![A meadow late in the afternoon](docs/images/golden_hour.jpg) |
| ![The home planet from 60 km up](docs/images/low_orbit.jpg) | ![The home planet from space](docs/images/globe.jpg) |

You start in a glade by a river, on a planet whose mountains, valleys and coasts were made by plates, rain and running
water. Every biome of the Earth, from rainforest to ice, lies within about 7 km, and seven towns stand on ground that suits
them: a Roman town, a walled medieval village, a desert market town, an Edo town, a mill town, a suburb and a city of the
near future.

| | |
| --- | --- |
| ![Just above the start: the wetland valley, terraced fields, the Roman town and the snow peak](docs/images/start/valley.jpg) | ![The Roman town among its fields, below the mountain](docs/images/start/roman_town.jpg) |
| ![The walled desert town in its sand basin, ringed by red cliffs](docs/images/start/desert_town.jpg) | ![The medieval village at the foot of the wooded slopes](docs/images/start/medieval_village.jpg) |

**Play Modern World** opens a present-day world: three cities and five towns, joined by highways and by trains you can ride
([docs/SCENES.md](docs/SCENES.md#the-modern-world)).

| | |
| --- | --- |
| ![The main avenue of Port Meridian](docs/images/modern/downtown.jpg) | ![Port Meridian between the plain and the snow mountain, with the railway and the road to its station](docs/images/modern/capital.jpg) |
| ![The station of Cedar Bay between the forest and the beach](docs/images/modern/coast_station.jpg) | ![Red Mesa at the edge of the desert](docs/images/modern/red_mesa.jpg) |

Every picture in this repository was rendered by the engine itself and can be regenerated with one command
(`docs\capture_screenshots.ps1`). The engine is written from scratch in Rust on [wgpu](https://wgpu.rs); it is
version 0.1.0 and runs on Windows, Linux and macOS (DirectX 12 or Vulkan on Windows, Vulkan on Linux, Metal on macOS).

## Autbot Studio: the editor inside the game

Press **F1** (or run `autbot studio`) and the game window becomes a visual editor over the live world. **Create** makes
towns from a sentence, cities, roads, buildings with rooms, people, traffic, landscapes and lights: fill in a short form,
click where it goes, ask for another version until you like it. **Ctrl+K** finds any command, object, scene, setting or
engine tool. There is a scene tree, an inspector that edits many things at once, move, rotate and scale gizmos, a
terrain brush that lies on the land, an asset browser, missions, the world validator, and New, Open and Save with a
recovery copy. Undo takes back anything, a whole town in one step. Every edit is an ordinary agent tool call, so people and
AI agents edit the same world at the same time. See [docs/STUDIO.md](docs/STUDIO.md).

![Autbot Studio: the scene tree on the left, a selected crate with its move arrows, the inspector on the right](docs/images/studio.jpg)

| Create a town, and the Missions tab | Find anything (Ctrl+K) |
| --- | --- |
| ![The Create form for a town or village](docs/images/studio_create.jpg) | ![Typing "town" lists things to create, scenes, settings and tools](docs/images/studio_find.jpg) |

*Drawn by the Studio's own code with sample data, over a picture made by the engine.*

### Undo, transactions and workspaces for many agents

Every change to the world, by an agent, the editor or the player, goes into a change journal: who made it, in
which workspace and transaction, and each thing before and after. `undo` / `redo` (Ctrl+Z / Ctrl+Y) take back a
call, a whole `batch` or a whole transaction; `rollback_changes` reverts one agent's work and keeps everyone
else's, listing conflicts; workspaces let an agent claim an area so others' edits there are refused. Every tool
accepts `_agent` and `_workspace`. Guide: [docs/EDITING.md](docs/EDITING.md).

### Hierarchy, prefabs and hot reload

Entities form a parent and child hierarchy (children follow their parent however it moves). `select`,
`transform_entities` (what a gizmo does: move, rotate, scale about a pivot, with snapping) and `duplicate_entities`
work on the shared selection. `create_prefab` saves a group as `prefabs/<name>.json`, `spawn_prefab` places copies
and `update_prefab` pushes edits to every copy while keeping each copy's own changes. Models, scripts and prefabs
reload when their files change, without a restart. See [docs/SCENE_EDITING.md](docs/SCENE_EDITING.md).

![One street-lamp prefab placed five times with different turns and sizes](docs/images/scene_editing_prefabs.jpg)

### Physically correct placement and the world validator

Objects rest where they physically can. `place_on_surface {mesh: "models/cup.glb", near: [x, y, z]}` puts a cup on
the table top under the point, a chair on the floor turned to face open space, a hanging lamp under the ceiling, a
car with all four tyres on the slope. `validate_world` checks a whole world (16,000 entities in well under a second)
for floating, buried, intersecting and unsupported objects, the wrong kind of support, blocked clearances,
unreachable doors, buildings without foundations and lights hanging from nothing; `fix_world` repairs what it can.
Rules are data (`rules/placement.json`). `capture_build` and `compare_builds` catch visual and frame-time
regressions between builds. See [docs/PLACEMENT.md](docs/PLACEMENT.md) and [docs/BUILDS.md](docs/BUILDS.md).

![Placement rules and the world validator](docs/images/placement_validator.png)

### Asset Manager

Point the engine at your asset library (local folders, mapped drives or `\\server\share` paths) and it indexes
every model, texture, material, animation and sound in the background: triangles, bounds and units, skeletons and
clips, texture resolution and PBR role, audio length, tags and licence. Search it in plain words, offline:

    autbot call asset_roots '{"add": "Z:/Asset Library"}'
    autbot call index_assets '{}'
    autbot call search_assets '{"query": "weathered American convenience stores, refrigerated displays and period vehicles"}'

Synonyms and era words are understood (shop = store, cooler = fridge, car = sedan; weathered, 1950s, retro), a
list split by commas comes back in groups that share their style words, and every result says why it matched.
`import_asset` then copies or converts the pick (OBJ, and FBX/USD/.blend through Blender) into the project in
metres with +Y up, with levels of detail, a collision hull and a thumbnail, ready for `spawn_entity`. Also
`find_duplicates`, `check_skeleton` (Mixamo, UE5/Quaternius, Rigify retargeting) and `asset_license`.
See [docs/ASSETS.md](docs/ASSETS.md).

![Thumbnails drawn by the Asset Manager: the example cottage, and a rock with its generated LODs](docs/images/asset_manager.png)

## Play it in 60 seconds

| System | You need | Launcher |
| --- | --- | --- |
| Windows 10 / 11 (x64) | a graphics card with a current DirectX 12 or Vulkan driver | double-click `Play Autbot.bat` |
| Linux (x64, X11 or Wayland) | a Vulkan driver: NVIDIA's own driver, or Mesa (`mesa-vulkan-drivers`) for AMD and Intel | `./play.sh` |
| macOS 11 or newer | any Metal Mac; Apple Silicon (M1 or newer) recommended | double-click `Play Autbot.command`, or `./play.sh` |

1. **Get the folder.** Download the package for your system from the
   [releases page](https://github.com/kingrebelf/Autbot-Game-Engine/releases) and unpack it, or
   `git clone https://github.com/kingrebelf/Autbot-Game-Engine.git`.
2. **Start the launcher for your system** (table above).
   - If the folder has no engine program yet (`autbot.exe` on Windows, `autbot` on Linux and macOS), the
     launcher builds one. That needs the Rust tools and takes a few minutes the first time; if they are missing
     it says so. `setup.bat` (Windows) or `./setup.sh` (Linux, macOS) checks your computer and prints what to install.
   - On macOS, a downloaded package is blocked by Gatekeeper the first time because it is not notarised. Run
     `xattr -dr com.apple.quarantine .` in the unpacked folder once, or right-click `Play Autbot.command` and pick Open.
   - The first start is fullscreen, with the quality level picked for your graphics card (`--preset auto`).
3. **Play.** A screen with all controls appears; press any key. On a Mac keyboard, hold `fn` for the `F1`-`F12` keys.

| Key | Action |
| --- | --- |
| Mouse, `W` `A` `S` `D` | look and move |
| `Shift` | run (flying: 6x speed) |
| `Space` | jump (flying: go up) |
| `F` | fly on / off |
| `F1` or `H` | show the controls again |
| `Esc` | menu: quality, resolution, fullscreen, time of day, HUD and subtitle size, key bindings, rumble, quit |
| `F2` | save a screenshot to `screenshots/` |
| `F3` | statistics display (HUD) on / off |
| `F11` | fullscreen on / off |
| `` ` `` (backtick) or `T` | console: type a command, press Enter |

What you choose in the menu is remembered in `autbot_settings.json`. Delete that file to start fresh.

### To orbit and back

- **By hand:** press `F` to fly, look up, and hold `Space` and `Shift`. Flying gets faster the higher you are:
  after about 30 seconds you are 60 km up, where the sky is black and the planet curves away below; after 50
  seconds you see the whole globe. Hold `Ctrl` and `Shift` to come back down.
- **By command:** open the console (`` ` ``) and type `orbit`. You are placed in free fall on a circular orbit 80 km
  up and circle the planet once every 26 minutes. `orbit 20000` orbits at 20 km. The movement keys are thrusters.
  `fly` leaves orbit and lets you steer again.
- **Home:** `respawn` puts you back where you started.

### Visit the moon

Open the console and type `goto Selene`. You stand on the moon, where gravity is a sixth of the planet's: jumps
are long and slow. `orbit` works there too. `goto Rust` takes you to the desert planet, `goto Terra` home, and
`bodies` lists every body with its distance. You can also fly to the moon by hand: it is about 5,000 km away,
under two minutes of flying with `Shift` held.

![The moon Selene from 20 km up](docs/images/moon.jpg)

## All controls

| Key | Action |
| --- | --- |
| Mouse | look around |
| W A S D | move |
| Shift | run on foot (sprint in third person); 6x speed when flying |
| Space | jump on foot; up when flying |
| Ctrl or C | down when flying |
| Tab | first / third person: your character seen over the shoulder |
| Right mouse button | third person: aim (hold) |
| Mouse wheel | flying speed; third-person camera distance |
| F | fly on / off |
| N | noclip on / off (fly through everything) |
| Esc | menu and settings; Esc again resumes |
| F1 | Autbot Studio, the visual editor ([docs/STUDIO.md](docs/STUDIO.md)) |
| H | controls screen |
| F2 | screenshot |
| F3 | HUD on / off |
| F11 | fullscreen on / off |
| ` or T | console; Enter runs a command, Esc closes it |
| Ctrl+Z / Ctrl+Y | undo / redo the last change to the world (also Ctrl+Shift+Z) |

More in [docs/PLAYING.md](docs/PLAYING.md).

## Command line

The program is `autbot.exe` on Windows and `autbot` on Linux and macOS (run it as `./autbot` from its folder).

    autbot.exe                      play in a window (same as: autbot.exe play)
    autbot.exe --preset ultra       quality: low, medium, high, ultra, extreme, or auto
    autbot.exe --scene FILE.json    load a scene at start
    autbot.exe headless             no window; agents render on demand
    autbot.exe mcp                  MCP server on stdio (starts an engine if none is running)
    autbot.exe call get_state       call a tool on the running engine from a shell
    autbot.exe tools                list every agent tool (add --markdown for a reference)
    autbot.exe shot --out a.png     render one screenshot and exit
    autbot.exe bench                timed fly-through, prints frame times
    autbot.exe help                 everything above, with all options

Options include `--size 1920x1080`, `--fullscreen`, `--windowed`, `--port N`, `--set key=value`, `--time 18.5`
and `--no-api`. Details: [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md).

## Documentation

| If you want to... | Read |
| --- | --- |
| install, start and look around | [docs/GETTING_STARTED.md](docs/GETTING_STARTED.md) |
| know every control and console command | [docs/PLAYING.md](docs/PLAYING.md) |
| edit the world visually (Autbot Studio, F1) | [docs/STUDIO.md](docs/STUDIO.md) |
| rebind keys, use a gamepad, add game actions | [docs/INPUT.md](docs/INPUT.md) |
| change the volume; play, place, mix and record sounds; dialogue, music, engines, rooms | [docs/AUDIO.md](docs/AUDIO.md) |
| turn your world into a game you can ship | [docs/GAMES.md](docs/GAMES.md) |
| understand planets, moons, coordinates and gravity | [docs/UNIVERSE.md](docs/UNIVERSE.md) |
| understand the clock, gravity, mass, falling, floating and swimming | [docs/PHYSICS.md](docs/PHYSICS.md) |
| make trees, objects and whole buildings breakable per game, with explosions and collapse | [docs/DESTRUCTION.md](docs/DESTRUCTION.md) |
| drive BeamNG vehicle mods with soft-body damage and handling; crashes between cars; simulation levels | [docs/VEHICLES.md](docs/VEHICLES.md) |
| tune a vehicle: engine, gears, suspension, tyres, aero, damage zones, paint, lights, seats | [docs/VEHICLE_EDITOR.md](docs/VEHICLE_EDITOR.md) |
| turn a town's roads into lanes, junctions, signals, crossings, parking and ramps | [docs/ROADS.md](docs/ROADS.md) |
| build a port, an airport or an industrial zone, and base a flying, sailing or hauling game on it | [docs/SITES.md](docs/SITES.md) |
| join towns and cities by highways, winding roads, gravel tracks or Roman roads, on a map or a whole planet | [docs/HIGHWAYS.md](docs/HIGHWAYS.md) |
| join towns by a railway with stations and trains that keep a timetable | [docs/RAILWAYS.md](docs/RAILWAYS.md) |
| fill the roads with traffic that obeys the rules | [docs/TRAFFIC.md](docs/TRAFFIC.md) |
| make your own planet or change the terrain | [docs/PROCGEN.md](docs/PROCGEN.md) |
| make a planet by plates, rain and rivers, and find places on it | [docs/PLANETS.md](docs/PLANETS.md) |
| drive the engine from an AI agent or a script | [AGENTS.md](AGENTS.md), [docs/AGENT_API.md](docs/AGENT_API.md), [docs/tools-reference.md](docs/tools-reference.md) |
| write gameplay scripts | [docs/SCRIPTING.md](docs/SCRIPTING.md) |
| read or write scene files | [docs/SCENES.md](docs/SCENES.md) |
| undo, redo, transactions, and several agents editing one world | [docs/EDITING.md](docs/EDITING.md) |
| save and load games (slots, quicksave, autosave) | [docs/SAVES.md](docs/SAVES.md) |
| show a game's own text, bars and messages on screen | [docs/GAME_UI.md](docs/GAME_UI.md) |
| build missions as data (objectives, dialogue, choices, checkpoints), test every branch, use the visual mission editor | [docs/MISSIONS.md](docs/MISSIONS.md) |
| add inventory, shops, property, XP, factions, police and wanted levels, stealth, combat, a phone and side activities | [docs/GAMEPLAY.md](docs/GAMEPLAY.md) |
| build cities of districts, give them residents with jobs, homes, routines and reactions, and city events | [docs/ARCHITECT.md](docs/ARCHITECT.md), [docs/POPULATION.md](docs/POPULATION.md) |
| edit scenes: parent and child, selection, gizmo transforms, prefabs, hot reload | [docs/SCENE_EDITING.md](docs/SCENE_EDITING.md) |
| play the animation clips of glTF characters and models | [docs/ANIMATION.md](docs/ANIMATION.md) |
| blend and sequence animations with state machines, blend spaces, layers, root motion and events | [docs/ANIMATION_GRAPHS.md](docs/ANIMATION_GRAPHS.md) |
| plant characters' feet on slopes, reach for things, play one character's clips on another | [docs/IK.md](docs/IK.md) |
| knock characters down as rag dolls, make them stagger when pushed and get up again | [docs/RAGDOLL.md](docs/RAGDOLL.md) |
| let characters open doors, sit, get into cars, pick things up, vault fences and face whoever talks | [docs/INTERACTIONS.md](docs/INTERACTIONS.md) |
| play in third person, tune the character controller and camera, give a game its player model | [docs/CHARACTER.md](docs/CHARACTER.md) |
| make rigged, animated people from a profile (body, face, blend shapes, skin, hair, clothes) from measured shapes and photographed skins, all built in | [docs/CHARACTER_STUDIO.md](docs/CHARACTER_STUDIO.md) |
| make skirts, coats and long hair swing and blow in the wind, give hair cards to characters | [docs/CLOTH_AND_HAIR.md](docs/CLOTH_AND_HAIR.md) |
| add smoke, fire, sparks, dust and other particle effects | [docs/PARTICLES.md](docs/PARTICLES.md) |
| light the night with lamps, torches, street lights and fires | [docs/LIGHTS.md](docs/LIGHTS.md) |
| place objects where they physically belong and check a world for floating, buried or blocked things | [docs/PLACEMENT.md](docs/PLACEMENT.md) |
| capture builds and catch visual and performance regressions | [docs/BUILDS.md](docs/BUILDS.md) |
| judge the picture against photographs from fixed views | [docs/REALISM.md](docs/REALISM.md) |

| dress towns with your own prop models by period, region and place | [docs/PROPS.md](docs/PROPS.md) |
| index, search and import your asset library (LODs, collision, thumbnails, licences) | [docs/ASSETS.md](docs/ASSETS.md) |

| make cutscenes with cameras, dialogue, subtitles, lip sync and directed voices | [docs/CINEMATICS.md](docs/CINEMATICS.md) |
| change quality and world settings | [docs/SETTINGS.md](docs/SETTINGS.md) |
| understand how it works | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/RENDERING.md](docs/RENDERING.md), [docs/VEGETATION.md](docs/VEGETATION.md) |
| measure and tune performance | [docs/PERFORMANCE.md](docs/PERFORMANCE.md) |
| build from source, run the tests | [docs/BUILDING.md](docs/BUILDING.md) |
| fix a problem | [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md), [docs/FAQ.md](docs/FAQ.md) |
| see worked examples | [examples/README.md](examples/README.md) |

## What it is

Autbot Engine is about 21,000 lines of Rust and WGSL (`src/*.rs`, `shaders/*.wgsl`) with no art assets at all:
every mesh, texture and planet is generated by code when the engine starts or while you move. The approach to
dense forest was inspired by the renderers shown in "The Next Generation Of Open Worlds" (PredCaliber), such as
Toni Macaroni's Chlorophyll.

Two things set it apart:

- **The world is a function, not a file.** A planet is a short recipe of noise layers. Height, rivers, forest
  density and the position of every tree are computed from the seed by the same code on the CPU and the GPU.
  A scene file only stores what was changed.
- **Agents are first-class users.** Everything a player or developer can do is also available through 429 tools,
  over a local JSON-RPC API and as MCP tools: look (screenshots), move, query the terrain, edit it, define
  planets, place objects, attach scripts, build and test missions, run play-tests, save and load scenes.
- **Games are data.** Missions are JSON graphs (objectives, dialogue with choices, branches, checkpoints, failure,
  alternate endings), and inventory, shops, property, XP, factions, crime and the police, stealth, combat,
  interactions, a phone and side activities are systems configured in JSON. A designer or an agent builds a
  whole campaign without touching Rust, checks every branch automatically (`simulate_player`) and edits it in a
  visual mission editor while the game runs. See [docs/MISSIONS.md](docs/MISSIONS.md) and
  [examples/crime-city](examples/crime-city).
- **An editor's toolkit, for people and agents alike.** Entities form a hierarchy (children follow their parent
  wherever it moves), share one selection, are moved, turned and scaled like a gizmo (pivots, local space,
  snapping), duplicated with their children and saved as prefabs that update their instances. Models, scripts and
  prefabs reload when their files change. See [docs/SCENE_EDITING.md](docs/SCENE_EDITING.md).

| System | Technique |
| --- | --- |
| Universe | Star, planets and moons on Kepler orbits, in 64-bit coordinates. The player lives in the frame of the body whose gravity dominates; everything sent to the GPU is relative to the camera, so there is no jitter at any distance. |
| Terrain | Each body is a cube-sphere with a CDLOD quadtree per face. Heights come from a layered noise recipe evaluated in the vertex shader and, identically, on the CPU for physics and queries. |
| Vegetation | Some sixty kinds of plants, rocks and deadwood with generated meshes and textures, streamed in tiles around the camera: about 1.2 million instances in memory on the default preset. |
| Grass | Blades in natural clumps that differ in height, shade and lean, with stems and seed heads from summer on, bunchgrass in dry country and wind waves. A far sward carries it to hillsides and skylines at 3.2 times the blade distance; only what is in view is drawn. |
| Forests | Laid out by ecological rules: trees compete for room by crown size and shade tolerance, stands have thickets, old growth and gaps with pioneers in them, slopes facing the pole carry other trees than slopes facing the equator, willows line rivers, seedlings grow near their parents ([docs/VEGETATION.md](docs/VEGETATION.md)). |
| Ports, airports, industry | One call builds a whole working place where it belongs and as its time had it: a port with channel, quays, cranes and ships, an airport with runways, stands and a terminal you can walk through from check-in to the gate, an industrial zone with loading docks. With flight procedures, shipping routes, cargo, transport jobs, and aircraft and ships that come and go ([docs/SITES.md](docs/SITES.md)). |
| Cities and people | Towns are laid out as real ones grew (survey grids, market towns, villages along a street, suburbs of closes), on land graded for their streets, with houses level with the road and rooms to walk into. Shops have a trade of their time, rooms fitted out for it and a name on their sign that an agent can change ([picture](docs/images/towns/gate_and_sign.jpg)). The architect plans cities of districts (downtown, neighbourhoods by wealth, shopping, industry, waterfront, parks, construction, farms, airport) by rule, with simpler copies of the buildings far away and furnished interiors near doors. Skylines follow from the size, region and wealth of a city, with 21 designs of tower from brick setbacks to twisted glass ([picture](docs/images/skyline.jpg)). Sixteen kinds of public building, from police stations and hospitals to water works, prisons and stadiums, are planned by department with period equipment, door plates and names of their own. Residents get homes, jobs, families, friends, personalities, needs and memories, choose what to do by utility, are simulated in four levels of detail, see and hear what happens, react, gossip about the player, and the city makes its own events ([docs/POPULATION.md](docs/POPULATION.md)). |
| Wildlife | Insects, fish, birds, waterfowl, and thirteen kinds of large animals sculpted in code from their real skeletons (deer, elk, caribou, gazelles, zebras, wildebeest, wild asses, bison, musk-oxen, mountain goats, wolves, lionesses): fur in strands close by, walk, trot and gallop with the footfalls of each kind and feet that stay where they are set, posed in the vertex shader with nothing simulated on the CPU. Herds feed at dawn and dusk and lie up at midday; wolves and big cats hunt them; startled animals freeze, wheel and run at their own pace, wait while you are about and drift back ([docs/PROCGEN.md](docs/PROCGEN.md#animals)). |
| GPU-driven drawing | Compute passes cull tiles, then instances, against the camera, four shadow cascades and last frame's depth pyramid (Hi-Z), pick a level of detail and fill indirect draw calls. |
| Level of detail | Full mesh, reduced mesh, then impostors baked at start-up, cross-faded by dithering; beyond the tree distance, a canopy layer in the terrain shader carries the forest to the horizon. |
| Lighting | Physically based shading with textured materials, ray-traced sun shadows with a denoiser (soft cascaded shadows without ray tracing), ray-traced light-probe global illumination, up to 4,096 clustered local lights, a top-down sky-occlusion map for shade under trees, screen-space ambient occlusion and bounce light, volumetric mist with sun shafts, wet surfaces and reflecting puddles, see-through glass with refraction. |
| Image | Temporal anti-aliasing and temporal upscaling (or NVIDIA DLSS), bloom, automatic exposure, AgX tone mapping. |
| Characters | glTF skeletal animation with blended clips, skinned by a compute shader: the CPU only works out bone matrices, far and unseen characters are posed less often, and crowds of hundreds cost a fraction of a millisecond of CPU. With ray tracing on, their shadows follow every pose. |
| Animation | glTF skeletons driven by JSON animation graphs: state machines with cross-fades, 1D and 2D blend spaces kept in phase, layers with bone masks, additive poses, root motion and events at clip times, authored by agents and scripts without recompiling. |
| Rag dolls and interactions | Any humanoid, the player's body included, becomes a rapier rag doll of twelve capsules with human joint limits and mass shares: limp, or powered towards the animated pose so pushes make it stagger, then up again face up or face down. Characters use the world through interaction points with procedural IK poses: doors swing under the hand, seats and benches, car seats with hands on the wheel and feet on the pedals, carrying, vaulting, stair treads and looking at the speaker. See [docs/RAGDOLL.md](docs/RAGDOLL.md) and [docs/INTERACTIONS.md](docs/INTERACTIONS.md). |
| Placement and validation | A rule table says how each kind of object rests (cups on surfaces, chairs on floors with seat room, lights under ceilings, cars on four tyres, buildings on foundations with reachable doors); `place_on_surface` finds the resting pose and `validate_world` / `fix_world` find and repair floating, buried, intersecting and blocked things over a spatial grid. |
| Build checks | `capture_build` records fixed camera views and frame times per build; `compare_builds` reports SSIM, RMSE, diff heatmaps and slowdowns. |
| Asset library | An index of your own asset folders and network shares, searched by meaning offline, with duplicate finding and one-call import (units, up axis, LODs by meshoptimizer, collision hulls, thumbnails, licence records). |
| World streaming | The surface is cut into 256 m cells; entities of far cells are unloaded into a world store (RAM, then disk) and come back as the camera nears, with a look-ahead along its velocity. 50,000 entities over 20 km cost 1.8 ms of CPU a frame instead of 27 ms. Saves keep every entity. See [docs/WORLD_STREAMING.md](docs/WORLD_STREAMING.md). |
| Sound | Everything synthesised on its own real-time thread (optional `.wav` on top): wind, leaves, water, birds; footsteps for 15 surfaces and 5 shoes; vehicle engines from rpm and load (inline-4 to V12, electric); adaptive music in layers and states that change on the bar line. 3D voices with distance, equal-power pan, Doppler, air absorption, occlusion by terrain and walls, doors between rooms; a reverb that follows the space you are in; six buses with sidechain ducking under dialogue. Checkable without ears through `audio_state`. |
| Third person | First or third person (`Tab`). In third person a spring-arm camera behind the shoulder (critically damped, pulls in when trunks, rocks or the ground get in the way, aim mode) and a character controller with walk, run, sprint, crouch, coyote-time jumps, slope limits and ground snapping; the body is a procedural mannequin or a game's own glTF model with a clip map. See [docs/CHARACTER.md](docs/CHARACTER.md). |
| Character Studio | People from a JSON profile or a sentence ("Ruth, 72, warm, weathered"): sex, age (2 to 100), ancestry, height, weight, muscle, posture, 8 body and 14 face sliders, with seeded facial differences so no two seeds look alike. Bodies and faces come from measured shapes, skin from eighteen photographed skins tinted by a melanin and haemoglobin model, all CC0 and built in. Eyes behind corneas, lashes, brows, teeth and tongue, 28 face blend shapes (blinks, brows, smile, jaw, the visemes lip-sync uses), 10 hair styles, beards and stubble, and 19 fitted, layered garments, on a UE-style skeleton with twist bones. A dressed person takes about a tenth of a second to make, 1.4 MB for a crowd and 3 MB up close. Same seed, same person; residents wear them. `create_character`. See [docs/CHARACTER_STUDIO.md](docs/CHARACTER_STUDIO.md). |
| Cloth and hair | Skirts, coats, hems and long hair are simulated (XPBD on a coarse proxy, pinned to the skin, capsule collisions from the skeleton, wind, inertia, teleport resets) and added in the GPU skinning pass; level of detail by distance and a particle budget. Hair is cut-out strand sheets that lie on collars and stay under hats. `cloth_state`, `set_cloth`. See [docs/CLOTH_AND_HAIR.md](docs/CLOTH_AND_HAIR.md). |

![Engine sound synthesised from rpm: a V8 against an inline-4](docs/images/audio/engine_rpm_sweep.png)

![Elk, deer, gazelles, wildebeest, bison, caribou, mountain goats and a zebra, all sculpted in code](docs/images/wildlife_kinds.jpg)

![Grass in clumps with seed heads: a prairie hollow, a hill with gazelles, a meadow and dry savanna](docs/images/grass.jpg)

![Inside a broadleaf forest laid out by competition for light: old trees, saplings, gaps](docs/images/forest_ecology.jpg)

Most leaves, needles, ferns, flowers and barks are photographs of the real thing (CC0 scans, [sources](assets/scans/SOURCES.json)),
used leaf by leaf from arm's length to the horizon:

![An oak, a birch trunk, a spruce and beech boughs](docs/images/trees_photo.jpg)

So is the natural ground, from the grains under your feet to the far mountains:

![Ground from photographs: a beach, a brook with cut banks, a canyon wall and wind ripples on a snowy ridge](docs/images/ground_photo.jpg)


![Character Studio: the nine presets, from a child to an 84-year-old](docs/images/charstudio_lineup.jpg)

| | |
| --- | --- |
| ![Two generated faces close up: Lena, 26, and Ruth, 72](docs/images/charstudio_face.jpg) | ![Generated people walking and running, each clip fitted to the body and the age](docs/images/charstudio_walk.jpg) |
| ![A coat and a skirt swinging mid-walk](docs/images/cloth_walk.jpg) | ![Hair styles: short, fade, bob, long, curly, afro, ponytail, bun](docs/images/hair_styles.jpg) |

![People dressed for their time: 1300 twice, Japan in 1600, 1770, 1870, 1925, 1950 and 1985](docs/images/charstudio_years.jpg)

Honest status: version 0.1.0. It is an engine with one star system and a first- and third-person controller, not a game.
The look is semi-realistic, not photoreal. Known problems are listed in
[docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md#known-problems).

| | |
| --- | --- |
| ![Third person in the forest](docs/images/third_person_forest.jpg) | ![Aiming over the shoulder](docs/images/third_person_aim.jpg) |
| ![A village built through the agent API](docs/images/village.jpg) | ![A planet defined by an agent, with its moon](docs/images/custom_planet.jpg) |
| ![The visual mission editor showing a branching mission](docs/images/mission_editor.jpg) | ![The gameplay HUD: dialogue choices, money and a wanted level](docs/images/gameplay_dialogue.jpg) |
| ![A side street of a planned North American town: lawns to the pavement, picket fences, smooth asphalt with a yellow centre line](docs/images/towns/street.jpg) | ![The same street after dark: lit rooms and street lamps](docs/images/towns/night.jpg) |
| ![The town from the air: a full street grid on land graded for it among wooded hills](docs/images/towns/air.jpg) | ![The kitchen of one of its houses, walked into from the street](docs/images/towns/kitchen.jpg) |
| ![A container port built by plan_site: a ship of a made-up line, cranes and a full yard](docs/images/sites/container_port.jpg) | ![The hall of its airport terminal: escalators, flight board and daylight](docs/images/sites/terminal_hall.jpg) |
| ![A city of districts planned by plan_city: downtown towers, neighbourhoods, a mall and an industrial estate](docs/images/city_districts.jpg) | ![Residents of a planned city walking to work on the pavement at half past eight](docs/images/residents_street.jpg) |
| ![Downtown streets of a planned city: four-lane avenue, marked junctions, a pocket park between the towers](docs/images/city_streets.jpg) | ![Downtown junction with four lanes, turn arrows, signals, cars parked at the kerb and wide pavements](docs/images/city_junction.jpg) |
| ![Three foxes driven by one animation graph: survey, a walk-run blend and a run](docs/images/anim_graph_fox.jpg) | ![The mannequin sitting on a bench through an interaction point: hips on the seat, shins down, hands on the knees](docs/images/interaction_sit.jpg) |
| ![The player's body knocked down as a full rag doll, lying face down](docs/images/ragdoll_player.jpg) | |

![200 animated glTF characters skinned on the GPU, with the HUD counting them](docs/images/gpu_skinning_crowd.jpg)

![GPU-skinned characters and a fox casting ray-traced shadows in their walking pose](docs/images/gpu_skinning_rt_shadows.jpg)

## Planets made by geology, not by noise

The preset `simulated` makes a planet the way a real one comes to be. Tectonic plates collide and raise ranges, winds
carry rain onto them and leave their far sides dry, and rivers wear the land down over millions of years until every one
of them runs downhill from its springs to the sea or to a lake. Biomes follow from that climate. It takes about 25
seconds the first time and is then kept on disk. Double-click **Play Genesis** to land on one, or type
`planet simulate 42` in the console.

![A simulated planet: ranges along its plate borders, rain shadows, rift lakes, trenches and rivers](docs/images/planets/map.jpg)

| | |
| --- | --- |
| ![Snow peaks with rainforest at the foot of their wet side](docs/images/planets/range.jpg) | ![A river in the valley it has cut, a torrent joining it](docs/images/planets/valley.jpg) |
| ![A lowland river between forest and savanna](docs/images/planets/lowland.jpg) | ![The same planet from orbit](docs/images/planets/orbit.jpg) |

Designers and agents steer it: `geology` sets the share of ocean, the number of plates, age, rainfall and lakes, and
takes ranges, rifts, seas and lakes drawn as paths, which rivers and rain then react to. `planet_report` lists the
continents, ranges, rivers and lakes and draws maps; `find_places` finds the best harbours, river mouths, passes and
valleys to build in. See [docs/PLANETS.md](docs/PLANETS.md).

## Graphics: ray tracing, global illumination, textures, lights and weather

On a GPU with hardware ray tracing (RTX, Radeon RX 6000 and newer, on Vulkan or DirectX 12) the engine traces
its sun shadows and its bounce light, and every GPU gets the textured materials, thousands of lights, wet weather,
see-through glass and temporal upscaling. Everything here has a setting (`describe_settings`) and turns off
without a restart; [docs/RENDERING.md](docs/RENDERING.md) explains how each part works.

![Ray-traced sun shadows (top) against the old shadow cascades (bottom)](docs/images/rendering/rt_shadows.jpg)

- **Ray-traced shadows.** One shadow ray per pixel against the terrain, every tree and its leaf cut-outs, and
  every entity, with soft edges that widen with distance from the caster like a real sun's. A denoiser
  (accumulation over frames plus edge-aware filtering) halves the grain. GPUs without ray tracing get
  percentage-closer soft shadows from the cascades instead. Settings `raytracing`, `rt_distance`, `rt_denoise`.
- **Global illumination.** Light probes in three nested grids around the camera (2.5, 10 and 40 m apart) are
  refreshed by tracing rays each frame, carrying two bounces of sun and sky light, so the forest floor under a
  thick canopy is dim and green and a clearing lights the trunks around it. Settings `gi`, `gi_probes`, `gi_bounce`.

![Bounce light: the old estimate (left) and traced light probes (right)](docs/images/rendering/gi_forest_floor.jpg)

- **Textured PBR materials up to 8K.** glTF models and BeamNG vehicles bring their own colour, normal,
  roughness, metal, occlusion and emissive maps, up to 8192 px. Textures are block-compressed (BC7 colour, BC5
  normals, BC4 masks; DDS files go up as they are), cached on disk, and streamed a mip level at a time, the models
  biggest on screen first, inside a memory budget. The sample Nissan Skyline drops from 159 MB of GPU memory to
  29 MB and looks the same. Settings `texture_size`, `texture_budget`, `texture_compression`, `texture_streaming`.

![A BeamNG car with its own textures](docs/images/rendering/pbr_car.jpg)

- **Thousands of lights.** Street lamps, signs, torches, fires and explosions are sorted into 3,456 screen
  clusters by a compute pass each frame, so up to 4,096 lights shade a frame (the presets use 512 to 4,096) and
  each pixel only pays for the few that reach it. Settings `max_lights`, `clustered_lights`.

![1,500 lights at night: the old 64-light limit (left) and clustered lighting (right)](docs/images/rendering/clustered_lights_before_after.jpg)

- **Rain that wets the world, puddles and glass.** Surfaces soak in a minute or two of rain and dry over about a
  quarter of an hour; rough stone and soil darken, everything gets a water film, and puddles fill gutters, ruts
  and paving joints, then dips, with ripples while it rains. Puddles reflect the street. Car windows, bus
  shelters and glTF `BLEND` materials are see-through and bend what is behind them. Settings `wetness`,
  `puddles`, `glass_refraction`.

![A rainy street before (left) and after (right): puddles that reflect the buildings](docs/images/rendering/wet_street_before_after.jpg)

- **Temporal upscaling and DLSS.** `render_scale` (or `quality`, `balanced`, `performance`) renders fewer pixels
  and `upscaler = taau` rebuilds the full picture over frames, much sharper than a plain stretch. NVIDIA DLSS
  Super Resolution is built in with `cargo build --release --features dlss` on Vulkan (steps in
  [docs/RENDERING.md](docs/RENDERING.md#dlss)); without it, or if it fails, the engine falls back to TAAU.

![Native (left), half resolution with TAAU (middle) and half resolution stretched (right)](docs/images/rendering/taau_crop.jpg)

- **Sky, clouds and water.** The sky is worked out from the air itself, with every order of scattering and ozone, so
  noon, golden hour, dusk and moonlight each get their real colours. Volumetric clouds have cauliflower tops, dark
  flat bases and bright rims, and hold the last light after sunset. All shade and every reflection takes its light from
  that sky, clouds included. Lakes and seas carry a real wind-sea spectrum: glitter towards the sun, clouds in the
  mirror, light through the crests. Nights are lit by the
  real moon: bright when it is full, starlit when it is down. Over a lit city the haze and the clouds glow a dull orange,
  its shade is warm instead of blue, and windows shine in long streaks on the water. Details: [docs/RENDERING.md](docs/RENDERING.md#sky-sun-stars-and-clouds).

![The same places before (left) and after (right): noon, golden hour, sunset, overcast](docs/images/rendering/sky_before_after.jpg)

| | |
|---|---|
| ![Evening on the coast, just before the sun is gone](docs/images/rendering/coast_evening.jpg) | ![Open water in a breeze](docs/images/rendering/open_sea.jpg) |
| ![A lake shore at midday](docs/images/rendering/shore.jpg) | ![Above the clouds](docs/images/rendering/above_the_clouds.jpg) |
| ![Tundra under snow in the morning](docs/images/rendering/snow.jpg) | |

![A city at 22:00 before (left) and after (right), from a roof and at a street corner; the town plan changed in between](docs/images/rendering/city_night_before_after.jpg)

![Lit windows across the water at night, before (left) and after (right)](docs/images/rendering/night_water_before_after.jpg)

- **Cloud shadows and HDR.** The clouds cast shadows that drift over the hills, the trees and the water, and
  the mist's sun shafts come through the gaps between them (`cloud_shadows`). On an HDR monitor with Windows HDR
  on, the picture goes out as scRGB or HDR10, with highlights up to the display's peak brightness and the
  interface at paper white (`hdr_output`, `hdr_peak_nits`, `hdr_paper_white`).

![Cloud shadows from the air: before (top) and after (bottom)](docs/images/rendering/cloud_shadows.jpg)

- **Skin, hair, car paint and cloth.** Skin scatters light under its surface, so shadow edges warm and ears glow
  red against the sun; hair has the two strand highlights of real hair and lets light through; car paint gets a
  clear coat, cloth a velvet sheen, and dirt turns to mud in the rain. glTF materials opt in by their extensions
  or names (skin, hair, clearcoat, cloth), and any entity by its data. Settings `skin_sss`, `hair_shading`,
  `material_layers`.

![Hair lit from behind: before (left) and after (right)](docs/images/rendering/skin_hair.jpg)

- **Shadows from lamps and fires.** Street lights, lamps, torches, campfires and explosions cast shadows. With ray
  tracing, each pixel traces soft shadow rays to the few lights that light it most; without it, the nearest lights
  get shadow maps. Settings `local_shadows`, `local_shadow_lights`, `local_shadow_maps`; `set_light {shadows}`.

![Street lights at night without (left) and with (right) their shadows](docs/images/rendering/local_light_shadows.jpg)

- **Ray-traced reflections.** Wet roads, puddles, glass, car paint, metal and water reflect what is really around
  them, including what is off screen or behind the camera, where screen-space reflections showed only sky.
  Settings `rt_reflections`, `rt_reflection_roughness`, `rt_reflection_distance`, `rt_reflection_plants`.

![A wet street: screen-space reflection (left) and ray-traced reflections (right), the puddle now mirrors the car](docs/images/rendering/rt_reflections.jpg)

- **Meshlets.** Buildings, props and vehicles can be drawn through GPU cluster culling (`meshlets`): in a downtown
  street it cuts draw calls from 1,022 to 632 and triangles from 1.4 M to 0.4 M, but on an RTX 4090 the frame was
  0.5 ms slower, so it is off by default.

Measured on an RTX 4090 at 2560 x 1440 on the `high` preset (flying over the forest, 900 frames): 14.9 ms a frame
(67 fps) with ray tracing and GI on, 10.1 ms (99 fps) with `raytracing` off. After the first start following an
update, the engine is ready in about 2 seconds (its shader pipelines are cached). Ray tracing is on by default where
the GPU has it. Not done yet: DLSS Ray Reconstruction and frame generation, virtual texturing.

Work in December 2026 took 30 % off the frame time of the same flight on a Tesla V100 (a server card without ray
tracing): 37.6 to 26.4 ms at 2560 x 1440 on `high`, and 50 to 32 ms in fast flight, with fewer stutters. The clouds are
marched at half size, plants and props that cast no visible shadow are left out of the shadow maps, and shaders do less
work per pixel for the same picture. [docs/PERFORMANCE.md](docs/PERFORMANCE.md) has the figures and the reasons.

Crowded cities have become cheaper too. The game window draws a frame while the world takes its next step, on another
thread, and the engine no longer goes through every entity of a city each frame to see what changed. A downtown street
at rush hour with ray tracing on takes about 26 ms at 1920 x 1080 in the benchmark on an RTX 4090, which counts CPU and
GPU time one after the other. In play the two overlap.

## A persistent, streamed world

The planet is cut into 256 m cells. Things in far cells are put away (in memory, then on disk) and come back as you
approach, sooner the faster you travel, so a whole planet of towns costs only what is near the camera: 50,000 objects
over 20 km went from 27 ms of CPU a frame to 1.8 ms. Saves keep every change. See [WORLD_STREAMING.md](docs/WORLD_STREAMING.md).

![All 20,000 objects live (left) and streamed by cell (right)](docs/images/world/streaming_on_off.jpg)

What happens while nobody looks is worked out from the clock: damage a storefront, leave town, skip three days and
come back, and it has been boarded up and is being repaired, the litter swept away. Watching it live gives the same
result. Rooms and furniture of a building load only within 80 m of it.

![A damaged storefront (left) and the same place three days later (right)](docs/images/world/storefront_days.jpg)

Terrain edits are no longer capped at 128: a spatial grid on the CPU and GPU lets a town use one per plot and road
(262,144 in a world). Entities are drawn by size on screen instead of the nearest 16,384, so far towers stay while small props
thin out, and adding a model while playing no longer stalls the game (170 ms to 0.04 ms).
See [TERRAIN_EDITS.md](docs/TERRAIN_EDITS.md) and [PERFORMANCE.md](docs/PERFORMANCE.md#entities-at-city-scale).

![2,025 terrain edits terracing a hillside](docs/images/world/terrain_edits.jpg)
![100,000 cubes and 12 towers: the nearest 16,384 (left) against drawing by size (right)](docs/images/world/entity_budget.jpg)

## Hard to break

- **A mistake costs one part of one frame, not the session.** Some twenty parts of the engine and every tool run behind
  a guard: an internal error is caught, logged to `autbot_faults.log`, listed in `get_state.faults`, and the world is
  saved once to the slot `recovered`. A part that keeps failing is switched off and the rest goes on.
- **Files from anywhere.** Damaged models, vehicle mods, sounds and scenes are errors with a reason. Scripts have a time
  limit and cannot put NaN into the world.
- **Nothing is lost.** Undo covers entities that have streamed out, files are replaced only once the new one is complete,
  a save that would leave something out is refused, and autosaves are written in the background while you play.
- **An API that stays up.** The agent server is part of the engine, with limits on everything a client can hold.
  Headless engines end with the agent that started them.

What was found and fixed: [docs/HARDENING.md](docs/HARDENING.md).

## Cinematics and voice

Cutscenes are timelines of cameras with real lenses (focal length, sensor, aperture and focus), a cut track
with cuts, dissolves, fades and whip pans, actors that move, animate, look and speak, dialogue with subtitles,
lights, weather, music cues, sounds and events. A voice director keeps voice profiles (age, pitch, rasp,
breathiness, pace, temperament, how the voice changes under stress), takes direction ("angry, 0.8, stress
*every*", pauses, breaths, laughs, interruptions, takes), turns each line into timed words, phonemes and
visemes for lip sync, and speaks it with a procedural formant voice, or aligns a recorded take. Change a line
and everything after it moves with it. `create_cutscene` builds a whole scene from a shot list
(establishing, over the shoulder, close-up, two-shot, tracking); `cutscene_state` and `dialogue_preview` let an
agent check it without watching or listening. Try `cutscene play lighthouse` in the console.

![The demo cutscene's timeline: cuts, cameras, actors with lip sync, dialogue, a light, music](docs/images/cinematic/timeline.png)

| | |
| --- | --- |
| ![One line performed neutral and angry: phonemes, visemes and pitch](docs/images/cinematic/phonemes_neutral_vs_angry.png) | ![Letterbox, subtitle and the editor timeline strip](docs/images/cinematic/overlay.png) |

Details: [docs/CINEMATICS.md](docs/CINEMATICS.md).

## Vehicles, roads and traffic

Vehicles are BeamNG mods driven by a soft-body simulation, and now they crash into each other: two cars dent
each other at every one of the 2000 solver steps a second, with momentum conserved. Every car runs at one of four
levels: a full soft body near you, a rigid body a little further out, a light car on its lane further still, and
an abstract position on a route in the distance. It switches between them without a jolt and keeps its dents.

No mod is needed for any of it. The built-in sedan, estate, hatchback, SUV, pickup and van are soft bodies too, with crumple zones, a bonnet
on hinges, bumpers that tear off, wishbone suspension and air-filled tyres. They are modelled like the real ones, with
shut lines and seals, a cabin behind the glass, layered paint, tyres with tread and number plates of their own. In a
crash the nose folds up and its paint cracks to bare steel, the windscreen crazes, the headlamps go out, and glass and
coolant stay on the road. Traffic cars become soft bodies only when they are in a crash, so a street
full of them stays cheap, and one setting turns damage off for a game that does not want it. Streets have the vehicles
of their year: upright saloons and delivery vans in 1930, round cars and buses in the 1950s and 60s, today's after that.

![Built-in vehicles: SUV, estate, pickup, van, town bus, a saloon of the 1950s and one of 1930](docs/images/vehicles/kinds.jpg)
![Two towns with the vehicles of their year: buses, saloons and a delivery van of 1930 above, a saloon and a bus of 1958 below](docs/images/vehicles/old_streets.jpg)
![A white saloon on a street at noon, traffic behind it](docs/images/vehicles/street_noon.jpg)
![The same street in the rain: a hatchback from behind, wet asphalt, traffic with its lamps on](docs/images/vehicles/street_rain.jpg)

![A built-in sedan after a wall: folded bonnet, cracked paint down to the steel, burst side windows](docs/images/vehicles/builtin_crash.jpg)

`road_network_build {settlement}` turns a town's roads into a lane-level network: lanes by direction, junctions
with a connector for every allowed turn, traffic signals with protected turns, pedestrian phases and green waves,
stop and yield signs, roundabouts, crosswalks and sidewalks, kerbside and lot parking, motorway ramps, closures and
lane-level routing with an emergency mode. Move a junction and only its roads, lanes and signals are rebuilt.
Towns and cities get this network, their residents and their traffic by themselves as soon as they stand or are loaded:
in a city of 300,000 more than 220,000 people live and work, up to 400 of them walk near you, thousands more are seen
down the streets, and some 2,000 cars drive round you, thickest downtown and at rush hour.

![Downtown at half past eight in a planned city of 300,000: people on both pavements and cars at the lights, nothing asked for but the city](docs/images/city_rush_hour.jpg)

`traffic_start {}` fills a network of your own with drivers who follow the car ahead, change lane and overtake, obey the
signals and signs, keep junctions clear, stop for pedestrians, park, pull over for ambulances and queue round
crashes, with five personalities from calm to aggressive.

Tyres know what they stand on: asphalt, gravel, grass, mud, sand, snow and ice each have their own grip, rain makes the
road slippery, and wheels throw up smoke, spray and dust. Cars, crates, water and trees share one physical world: a car
scatters cones, is stopped by a concrete block, floats for half a minute in a lake and goes down by the nose, and a tree
that falls on it dents the roof.

`plan_highways {build: true}` joins every town, port and lone place by a whole road network in seconds: motorways with
slip roads, main and secondary roads, winding roads with hairpins for racing, lanes, gravel tracks or paved Roman roads,
as the period, region, traffic and land call for. Bends are banked and open gradually, bridges cross rivers and other
roads, barriers and signs stand where they are needed, and surfaces age. `plan_world` lays out the cities and main roads
of a whole planet, and `build_world_area` builds the part round you. Guide: [docs/HIGHWAYS.md](docs/HIGHWAYS.md).

| | |
| --- | --- |
| ![A motorway between a wood and a marsh, planned by plan_highways](docs/images/highways/motorway_air.jpg) | ![Cities and main roads planned for a whole planet by plan_world](docs/images/highways/planet_map.jpg) |

`plan_railways {build: true}` joins towns by a railway: trains of the period keep a timetable, stop at the platforms and go on. Walk up to one, board it, sit down by a window and get off at the next town; the start world has a line between its newer towns ([docs/RAILWAYS.md](docs/RAILWAYS.md)).

![An electric train of 2010 stands at the platform of a small town](docs/images/railways/electric.jpg)
![A steam train of 1895 on its way through a snowy wood, smoke trailing over its carriages](docs/images/railways/steam.jpg)
![Aboard a train of 1895: varnished panels, brass racks and red seats, the station outside the windows](docs/images/railways/inside_1895.jpg)
![Aboard a train of 2010: yellow poles at the doors, strips of light, blue seats](docs/images/railways/inside_2010.jpg)

Every vehicle can be tuned live through the agent API (engine curve, gears, suspension on the mod's own beams,
tyres, brakes, aero, ballast, damage zones, paint), has working lights and indicators, moving gauges, and reports
its seats, doors and pedals for characters getting in.

| | |
| --- | --- |
| ![A signalled junction on a town's main road: lane lines, stop lines, turn arrows, crossings and signal heads, generated by road_network_build](docs/images/traffic/junction_markings.jpg) | ![Two BeamNG R34s after a head-on crash: both fronts crumpled, a door sprung open](docs/images/traffic/r34_head_on.jpg) |

Details: [docs/VEHICLES.md](docs/VEHICLES.md), [docs/VEHICLE_EDITOR.md](docs/VEHICLE_EDITOR.md),
[docs/ROADS.md](docs/ROADS.md), [docs/TRAFFIC.md](docs/TRAFFIC.md).

## Destruction

Things break as their material does, by the energy it really takes. Glass shatters, planks splinter, brick and
concrete fall into chunks, posts shear off. A breached building opens into its walls, floors and roof; a support graph
decides what still stands, and what does not comes down storey by storey. `explode` sends out a real blast wave that walls
and hills shield. Each game chooses how much of this it wants (`set_destruction`), and `restore` puts everything back.

![A brick house brought down by a charge inside it: bricks, floor slabs and pieces of roof between its neighbours](docs/images/destruction_house.jpg)

![A Skyline R34 goes through a wooden fence at 77 km/h (left) and a brick wall (right), which takes it down to 47 km/h, breaks its side windows and leaves the bricks beside the hole standing](docs/images/vehicle_breaks.jpg)

Details: [docs/DESTRUCTION.md](docs/DESTRUCTION.md).

## Console commands

Press `` ` `` or `T`, type a command, press Enter. `help` lists them all.

    fly | noclip | walk             movement mode
    speed <m/s>                     flying speed; speed walk|run|jump <v> for the others
    tp <x> <z> [y]                  teleport, in metres east and south of the spawn site
    tp ll <lat> <lon> [alt]         teleport to a latitude and longitude
    goto <body> [lat lon [alt]]     travel to a planet or moon
    orbit [alt]                     free-fall in a circular orbit
    bodies                          list the star system
    up [metres] | pos | look <yaw> <pitch> | respawn
    time <hours>                    time of day, 0 to 24; timescale <x> runs the day cycle
    preset low|medium|high|ultra|extreme
    set <key> <value>               change one setting; get <key>; settings
    seed <n>                        generate a different world
    planet simulate <seed>          make the planet by plates, rain and rivers; planet report; planet find harbour
    spawn <mesh> [x y z]            place an object; delete <id>; entities
    flatten [r] [h] | raise [r] [h] | clear [r] | undo_terrain
    undo [n] | redo [n] | history   take back or redo changes to the world (Ctrl+Z / Ctrl+Y)
    census [r]                      count the vegetation around you
    script <rhai code>              run a line of script
    save <file.json> | load <file.json>
    screenshot [path.png] | admin on|off | hud | cls | quit
    controls | menu | pause | resume | version

Full reference with examples: [docs/PLAYING.md](docs/PLAYING.md).

## Quality presets

| Preset | Individual trees to | Shadows | Anti-aliasing | Frame time at 2560 x 1440 on an RTX 4090 |
| --- | --- | --- | --- | --- |
| `low` | 1.5 km | 1024 px, 300 m | TAA | 5.6 ms (180 fps) |
| `medium` | 3 km | 2048 px, 500 m | TAA + 4x MSAA | 6.3 ms (159 fps) |
| `high` (default) | 5 km | 2048 px, 700 m | TAA + 4x MSAA | 7.1 ms (140 fps) |
| `ultra` | 10 km | 4096 px, 1000 m | TAA + 4x MSAA | 10.2 ms (98 fps) |
| `extreme` | 16 km | 4096 px, 1400 m | TAA + 4x MSAA | 12.6 ms (79 fps) |

`--preset auto` picks `high` for a dedicated graphics card, `medium` for integrated graphics and `low` otherwise.
Change the preset in the Esc menu, with `--preset`, or with the console command `preset ultra`; change any single
value with `set`. `render_scale` below 1 (or `quality`, `balanced`, `performance`) renders fewer pixels and the
temporal upscaler rebuilds the full picture. These frame times are from the first releases, before ray tracing and GI; see
[Graphics](#graphics-ray-tracing-global-illumination-textures-lights-and-weather) for the current ones.
All settings: [docs/SETTINGS.md](docs/SETTINGS.md). How the numbers were measured: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Connecting an AI agent

The engine speaks the Model Context Protocol (MCP) over stdio and JSON-RPC over HTTP on your own machine.
Start with [AGENTS.md](AGENTS.md); the guide is [docs/AGENT_API.md](docs/AGENT_API.md).

**Claude Code.** Run `claude mcp add autbot -- C:\path\to\autbot.exe mcp` (Linux and macOS:
`claude mcp add autbot -- /path/to/autbot mcp`), or put this in `.mcp.json`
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
should work without a window, and add `--port N` to use a port other than 7777.

**No MCP.** POST JSON to `http://127.0.0.1:7777/rpc`:

    curl -s http://127.0.0.1:7777/rpc -d "{\"method\":\"command\",\"params\":{\"line\":\"orbit\"}}"

The MCP server joins an engine that is already running, so if you are playing in a window the agent works in your
session and you can watch it. If none is running it starts one.

## Building from source

You need the Rust toolchain (stable, 1.88 or newer) and a C linker: the Microsoft C++ build tools on Windows,
`build-essential` (or your distribution's equivalent) on Linux, the Xcode command line tools on macOS.
`setup.bat` (Windows) or `./setup.sh` (Linux, macOS) checks everything and tells you exactly what to install; it
installs nothing itself.

    git clone https://github.com/kingrebelf/Autbot-Game-Engine.git
    cd Autbot-Game-Engine
    cargo build --release
    target/release/autbot          (target\release\autbot.exe on Windows)

The first build downloads the crates listed in `Cargo.lock` and takes a few minutes. `cargo test --release` runs
the tests. Step-by-step instructions: [docs/BUILDING.md](docs/BUILDING.md).

Platform status: every push is built, tested and linted on Windows, Linux and macOS (Apple Silicon) by CI.
Pushing a tag such as `v0.2.0` builds ready-to-play packages for all three (Windows x64, Linux x64, and one macOS
binary for Apple Silicon and Intel) and attaches them to a GitHub release. Playing has been tested on Windows;
see [docs/BUILDING.md](docs/BUILDING.md#supported-platforms) for what has been checked on each system.

## Troubleshooting

| Problem | Try |
| --- | --- |
| The launcher says the build tools are missing | Run `setup.bat` (Windows) or `./setup.sh` (Linux, macOS); it prints what to install. Or put a prebuilt engine from the releases page next to the launcher. |
| The game stops with an error at start | Update the graphics driver. The message, and `autbot_crash.log`, say what went wrong. |
| Black or garbled picture | Windows: force the other graphics backend with `set WGPU_BACKEND=dx12` (or `vulkan`), then start again. Linux: update the Vulkan driver; `vulkaninfo --summary` should list your graphics card. |
| macOS says the app "cannot be opened" or is "damaged" | The download is not notarised. In the unpacked folder run `xattr -dr com.apple.quarantine .` once. |
| `./play.sh: Permission denied` | `chmod +x play.sh setup.sh bench.sh autbot` |
| Too slow | Esc, then lower "Quality"; or `"Play Autbot.bat" --windowed --preset low --size 1280x720` (or `./play.sh --windowed ...`). |
| Settings are in a bad state | Delete `autbot_settings.json`. |
| The mouse is stuck in the window | Press `Esc`. |

More: [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md).

## Project layout

    Play Autbot.bat     start the game (builds it first if needed)
    Play Modern World.bat  three modern cities and five towns joined by highways and a railway (docs/SCENES.md)
    Play Earth.bat      the real Earth with ten major cities (docs/EARTH.md)
    Play Genesis.bat    a planet made from its seed by plates, rain and rivers (docs/PLANETS.md)
    setup.bat           check your PC for the build tools (install.ps1 does the work)
    bench.bat           run the benchmark
    src/main.rs         command line, window, input, launch modes
    src/engine.rs       engine core: update loop, console commands, frames of reference
    src/universe.rs     star system, bodies, orbits, sites
    src/procgen.rs      noise, terrain recipes, biomes, scatter rules (mirrored in shaders/planet.wgsl)
    src/terrain.rs      cube-sphere CDLOD quadtree
    src/forest.rs       vegetation tiles: streaming, placement, collision
    src/treegen.rs      plant, rock and deadwood meshes with LODs
    src/vegtex.rs, groundtex.rs, scans.rs, impostor.rs    generated and photographed textures, impostor atlases
    src/renderer.rs     wgpu renderer: pipelines and passes
    src/culling.rs, hiz.rs, shadows.rs, postfx.rs, perf.rs    culling inputs, depth pyramid, cascades, post-processing, timers
    src/player.rs       the player's physics: walk, swim, fly, noclip, orbit
    src/character/      third-person character: motor, mannequin body, animation adapter (docs/CHARACTER.md)
    src/camera3p.rs     third-person spring-arm camera
    src/scene.rs        entities, primitive meshes, glTF import
    src/architect/      towns, cities of districts, roads, buildings and interiors by rule; building distance tiers
    src/population/     residents: generation, daily life, perception and reactions, city events
    src/nav/            pathfinding, NPC agents and avoidance
    src/assets/         Asset Manager: library index, search, duplicates, import, LODs, collision, thumbnails

    src/audio.rs        sound: the world heard, 3D voices, dialogue, music and engine tools (audio_*.rs: mixer, spatial, reverb, music, engines, footsteps)
    src/script.rs       Rhai scripting API
    src/gameplay/       missions (graphs, validator, simulator) and gameplay systems as pure rules
    src/gameplay_api.rs gameplay glue: tools, HUD, hot reload of missions/ and gameplay/, saves
    tools/mission-editor/  the visual mission editor (served at /missions/editor)
    src/sceneedit/      scene editing: hierarchy, selection, transforms, prefabs, hot reload
    src/settings.rs     settings, ranges, presets, the user settings file
    src/tools.rs        the registry of agent tools; src/agent.rs implements most of them
    src/editor/         change journal: undo/redo, transactions, rollback, workspaces
    src/api.rs, mcp.rs  local HTTP JSON-RPC server, MCP stdio server
    src/ui.rs           controls screen and Esc menu
    src/bindui.rs       key bindings screen
    src/game_ui.rs      game UI widgets and tools (src/widgets.rs draws them)
    src/rumble.rs       controller rumble
    src/studio/         Autbot Studio, the visual editor (egui panels, picking, gizmos)
    src/splash.rs       the "Made with Autbot" splash screen and window icon
    assets/branding/    Autbot logo, splash screen and icons (see BRANDING.md)
    shaders/            WGSL shaders, embedded at build time
    scenes/             scenes shipped with the engine
    examples/           tested example scenes and scripts
    tests/              integration tests and the agent smoke test
    docs/               documentation and docs/images

## Not in this build

So nobody has to look for them: multiplayer, more than one simulated star system at a time, caves or overhangs,
and verified macOS support.

Changes are recorded in [CHANGELOG.md](CHANGELOG.md). To contribute, read [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

The Autbot Engine License: MIT plus one condition. You may use, change and redistribute the engine for free,
including in commercial games, as long as your game opens with the unchanged "Made with Autbot" splash screen
and you do not use the Autbot name or logo as your own. See [LICENSE](LICENSE) and [BRANDING.md](BRANDING.md).
