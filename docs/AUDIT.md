# Feature-gap audit: what an agent-native open-world engine still needs

Date: 2026-12-06. Compared against what Unreal Engine 5, Unity 6 and Godot 4 ship, plus what an
engine built to be driven by AI agents should have on top. The earlier hardening review (bugs and
safety fixes in the agent API, settings and scenes) is now [HARDENING.md](HARDENING.md).

## What Autbot already does well

These are at or beyond the level of the big engines for this kind of game, so they are not repeated below.

- **Agent control.** 77 tools over MCP, HTTP JSON-RPC and the shell from one registry, with schemas,
  validation, "did you mean" hints, batching, deterministic `step`, `play_test` with checks, event polling,
  scene snapshots and diffs, screenshots that wait for streaming. No mainstream engine has this built in.
- **Procedural worlds.** Spherical planets in a star system with derived physics (Kepler orbits, gravity from
  mass, spin-driven day and night), 26 Earth biomes, flora and shape dials, procedural trees and textures,
  GPU-driven culling, Hi-Z occlusion, impostors and voxel proxies for long draw distance.
- **Navigation and maps.** Pathfinding with 16 movement profiles across terrain, roads, doors and stairs;
  NPC behaviours; 11 map styles from area to galaxy.
- **Destruction phase 1** (trees), **scripting** (Rhai with limits), **swimming and underwater**,
  **cross-platform builds and releases**, **branding**.

## How to read the list

Each gap has a priority:

- **P0**: a game made with Autbot today cannot ship without it, or every game will build its own copy.
- **P1**: expected by players or developers of an open-world game; the big engines all have it.
- **P2**: important for scale, polish or a wider range of games.
- **P3**: nice to have, or only for some kinds of game.

"Agent angle" says what an agent needs from the feature beyond what a human developer needs.

## P0: blocking for any shipped game

| # | Gap | Today | What the big engines have | Recommendation | Agent angle |
|---|---|---|---|---|---|
| 1 | **Audio** | None at all. No sound device, no mixer, no sounds. A silent forest is the most obvious thing missing in play. | Unreal MetaSounds, Unity AudioSource/Mixer, Godot AudioServer: 3D positional sound, buses, reverb, streaming. | A small mixer on `cpal` with 3D panning and distance falloff, buses (master, ambience, effects, music, voice), and **procedural sound** first, in keeping with the engine: wind that follows wind speed and altitude, rain, water lapping, footsteps by ground type, birdsong by biome and time of day, tree creak and fall. Then `.wav`/`.ogg` playback for game sounds. Must run with no audio device (headless, CI). | `play_sound`, `set_audio`, `audio_state` tools; script `play_sound(...)`; a way to check sound without ears: `audio_state` reports what is playing, its level at the listener, and a loudness meter per bus. |
| 2 | **Save games** | `save_scene`/`load_scene` dump the world to JSON, which is the right foundation, but there are no save slots, no quicksave, no autosave, no "continue" and no save metadata. Each game would have to build these. | Unity and Godot leave saves to the game, Unreal has SaveGame slots; every shipped open-world game has slots, autosave and quicksave. | Save slots in a per-user `saves/` folder on top of the scene format, with metadata (time played, body, position, date, engine version) and a thumbnail. F5 quicksave, F9 quickload, autosave every N minutes (setting), "Continue" and "Load" in the Esc menu. Version field so old saves can be migrated. | `save_game`, `load_game`, `list_saves`, `delete_save`; agents use slots to checkpoint before a risky change and roll back. |
| 3 | **Input mapping and gamepads** | Keys are hard-coded in `main.rs` (WASD, Shift, Space, C/Ctrl, F, N, M, F1-F3, F11). No gamepad, no rebinding, no per-game actions. | Unreal Enhanced Input, Unity Input System, Godot InputMap: named actions, rebinding, gamepads, dead zones, contexts. | An action map (`move`, `look`, `jump`, `run`, `crouch`, `interact`, `primary`, plus game-defined actions) loaded from the settings file; keyboard, mouse and gamepad (`gilrs`) bindings; rebinding in the Esc menu and by tool; scripts read actions, not keys. | `get_bindings`, `set_bindings`, `define_action`; `set_input` gains named actions so play-tests drive game actions. |

## P1: expected for an open-world game

| # | Gap | Today | Recommendation | Agent angle |
|---|---|---|---|---|
| 4 | **Character animation** | No skeletal meshes, no animation. NPCs are primitives or static glTF; the player has no body. | glTF skins and animation clips, a GPU skinning path in the renderer, a blend tree (idle, walk, run, swim) driven by speed, and foot IK on terrain. Reuse the 65-bone Quaternius skeleton the other projects use. | `play_animation`, `list_animations`; NPCs pick clips from their pace automatically. |
| 5 | **Rigid-body physics** | Dynamic entities fall, bounce, float and feel drag, but do not collide with each other or with trees, do not tumble, and have no joints. | Adopt `rapier3d` for contacts, rotation, joints and character controller sweeps; keep the engine's own gravity and buoyancy as forces fed to it. | `raycast` and `overlap` against bodies; `add_joint`; physics debug view in screenshots. |
| 6 | **Weather** | Clouds drift, but there is no rain, snow, fog banks, storms, lightning or wet surfaces, and no weather state. | A weather system per biome and season (cloud cover, precipitation, wind, fog) that drives clouds, particles, wetness on the ground shader, audio and plant sway. | `set_weather`, `get_weather`, forecasts; events `weather_changed`. |
| 7 | **Particles and effects** | None (no dust, splashes, sparks, smoke, fire, leaves). | A GPU particle system with emitters defined in JSON (rate, lifetime, velocity, size and colour over life, collision with terrain and water) and built-ins for splash, dust, smoke, fire, leaves, rain and snow. | `spawn_effect {kind, position}`; effects listed in `describe_engine`. |
| 8 | **Game UI for games** | The engine has its own HUD, console, menu and minimap, but a game cannot show its own text, bars, prompts or menus. | Retained UI widgets (text, image, bar, button, list, panel) laid out by anchors, styled by theme, defined from scripts and JSON, with focus that works on gamepad. | `ui_show`, `ui_update`, `ui_remove`; screenshots include UI; events for clicks. |
| 9 | **Local lights** | Only the sun, sky and emissive entities. No point or spot lights, so no lanterns, fires, windows at night or torches. | Clustered forward lights (thousands) with a few shadowed spot lights; emissive entities can own a light. | `light` parameter on `spawn_entity`; `set_light`. |
| 10 | **Profiler** | Mostly there: `profile` and the HUD give GPU timestamps per render pass and CPU times for streaming and frame building. The simulation (player, scripts, NPCs, destruction, sound) was not timed, and `profile` did not return the per-stage breakdown. | Time every simulation step and return the breakdown from `profile` (done). Later: a Chrome-trace or Tracy export for deep dives. | `profile {frames}` returns `stages.gpu_ms` and `stages.cpu_ms`, so an agent can compare two runs and see what got slower. |
| 11 | **Packaging a game** | Releases ship the engine. A game made with it (its scenes, scripts, assets, settings, start scene) has no way to be packaged as its own product. | `autbot package --game <folder> --out <dir>`: copies the engine executable, the game's content and a launcher per platform, sets the start scene, window title and icon, and keeps the required Autbot splash. Uses the existing release workflow. | `package_game` tool; a `game.json` manifest agents can write. |

## P2: scale, polish and range

| # | Gap | Recommendation |
|---|---|---|
| 12 | **Asset pipeline and hot reload** | Watch scripts, scenes, glTF and textures on disk and reload them in place; an asset cache with content hashes; texture import (PNG/KTX2 with mipmaps and compression) for entity materials, which today are flat colours. |
| 13 | **Materials for entities** | Entities have colour and emissive only. Add PBR materials (albedo, normal, roughness, metal textures) for glTF and primitives, using the same lighting as terrain. |
| 14 | **Entity limit** | The renderer draws at most 4096 entities while the API allows 20,000 ([HARDENING.md](HARDENING.md)). Grow the buffer, instance identical meshes, and stream entities by tile like vegetation. |
| 15 | **Gameplay framework** | Common systems every game rebuilds: trigger zones (enter/leave events), interactables, inventory and items, health and damage, quests and dialogue, a global key-value game state saved with save games. Ship them as optional modules with tools. |
| 16 | **Networking** | No multiplayer. Start with a server-authoritative model over UDP (`quinn` or `renet`) with entity replication and client prediction for the player; the deterministic `step` already helps. Hosting can use the droplet. |
| 17 | **Replays and determinism** | `play_test` is deterministic for a run, but there is no recorded input replay. Record inputs and tool calls with seeds so any session can be replayed exactly, which also gives agents bug reproductions. |
| 18 | **Editor in the window** | Everything is done by tools or console. Add a light in-game editor: select with the mouse, move/rotate/scale gizmo, inspector for an entity's fields, undo. Agents keep using tools; people get a visual way in. |
| 19 | **Seasons and ecology** | Plants do not change with seasons; trees regrow only after destruction. Seasonal colour, snow cover and growth fit the procedural forests. |
| 20 | **Accessibility** | Subtitles for sounds, colour-blind safe UI and maps, UI scale, hold-to-toggle options, remappable controls (item 3). |

## P3: later or game-specific

| # | Gap | Notes |
|---|---|---|
| 21 | Localisation | String tables for UI and game text; matters once games ship to stores. |
| 22 | Vehicles | Wheel and boat physics on top of item 5; navigation already has car, truck and boat profiles. |
| 23 | Cinematics | `camera_path` exists; a timeline with camera, entity and audio tracks would follow. |
| 24 | Mod support | Games could load extra scenes, scripts and assets from a `mods/` folder with the same tool registry. |
| 25 | Consoles and mobile | wgpu reaches them in part; not worth it until a game needs it. |
| 26 | Water simulation | Rivers that flow downhill, waves and shore foam beyond today's lakes and seas. |
| 27 | Alien biomes | Deferred until reference images arrive (Ben, 2026-12-05). |

## Plan

Work starts at the top of P0 and goes down. Each item lands as its own pull request with tests, tools listed in
`docs/tools-reference.md`, a guide in `docs/` and a changelog entry. Areas other workstreams own (settlements and
buildings, biomes and low-poly looks, the minimap) are not touched here.

| Item | Status |
|---|---|
| 2 Save games | done ([SAVES.md](SAVES.md)) |
| 3 Input mapping and gamepads | done ([INPUT.md](INPUT.md)); rebinding from the Esc menu still to do |
| 1 Audio | done ([AUDIO.md](AUDIO.md)); music playback (streamed .ogg) and reverb still to do |
| 10 Profiler | done: simulation steps timed, `profile` returns the breakdown |
| 11 Packaging a game | done ([GAMES.md](GAMES.md)) |
| 5 Rigid bodies | done (rapier): tumbling, stacking, entity-entity, trees, player pushes; joints and vehicles still to do |
| 4 Animation | clips, blending, play once done ([ANIMATION.md](ANIMATION.md)); state machines, IK, root motion and morph targets still to do |
| 7 Particles | done ([PARTICLES.md](PARTICLES.md)): 14 presets, lit, sorted; textures/flipbooks and GPU simulation still to do |
| 9 Local lights | done ([LIGHTS.md](LIGHTS.md)): 64 point/spot lights per frame, firelight; shadows from local lights still to do |
| 8 Game UI | text, panels, bars and toasts done ([GAME_UI.md](GAME_UI.md)); images, buttons, focus and click events still to do |
