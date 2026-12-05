# Frequently asked questions

<!-- UPDATE-AFTER-MERGE: re-read every answer after the rebuild branches land. The answers about
     the world shape (planet), the look (lighting, vegetation), saving, tests and the licence
     are the ones most likely to be out of date. -->

## General

**What is Autbot Engine?**
A small open-world game engine written in Rust. It generates a large forested world from a seed, lets a person
walk and fly through it, and lets programs (AI agents in particular) inspect and change the same world through
a local API.

**Is it a game?**
Not yet. It is an engine with one world and a first-person controller. There are no goals, enemies or inventory.
You can explore, build with console commands, and script behaviour.

**How finished is it?**
Version 0.1.0. The parts described in these documents work and were tested, but the engine is in the middle of
a large rebuild, and file formats and the API can still change. See the [roadmap](../README.md#roadmap).

**What do I need to run it?**
Windows 10 or 11 and a graphics card with a current driver supporting DirectX 12 or Vulkan. The reference
machine is a high-end desktop; on weaker hardware use `--preset low`. There are no measured minimum
requirements yet.

**Does it run on Linux or macOS?**
Unknown. Nothing in the code is Windows-specific, but only Windows has been built and tested. See
[BUILDING.md](BUILDING.md#linux-and-macos-notes-unverified).

**Does it need the internet?**
No. Building from source downloads Rust crates once. The engine itself makes no network connections; its API
server listens only on your own machine (`127.0.0.1`).

**What licence is it under?**
None has been chosen yet, which legally means all rights are reserved by the author. This will be settled before
a public release.

## The world

**How big is the world?**
A whole planet: the home planet has a 320 km radius by default (`planet_radius`), with a moon and a second planet in the same star system. More bodies can be added with `define_body`.

**Where is the world stored?**
Nowhere. Terrain, rivers and every tree are computed from the seed when needed. The executable is about 20 MB
and has no data files. See [WORLD_GENERATION.md](WORLD_GENERATION.md).

**How many trees are there?**
About 170 million in the default world, by the placement rules. Around 700,000 plants are loaded at any moment on
the high preset.

**Will I see the same world as someone else?**
Yes, with the same seed and world settings. `seed 42` in the console gives a different one.

**Can I change the terrain?**
Yes, with circular edits: `flatten`, `raise` and `clear` in the console, or `edit_terrain` through the API.
Edits are saved in scene files. There is no free-form sculpting or digging of caves.

**Is my progress saved?**
Only when you save a scene: `save my.json` in the console. Start with `--scene my.json` to continue. Nothing is
saved automatically.

**Why do distant trees look like blocks?**
Mid-distance trees use a voxel crown as their level of detail. It is a property of the current renderer; the
vegetation is being rebuilt.

## Agents

**What can an AI agent do in the engine?**
Everything a player can, and more: move and look, take screenshots, query the terrain, edit it, place and remove
objects, attach scripts, change settings, save and load scenes, and press the player's keys for play-testing.
See [AGENT_API.md](AGENT_API.md).

**Which agents work with it?**
Any MCP client (Claude Code and Codex configurations are in the [README](../README.md#connecting-an-ai-agent)),
and anything that can send an HTTP POST with JSON.

**Can I play while an agent works?**
Yes. The agent joins the running engine, so you share one world and one camera. If the agent moves the camera,
your view moves.

**Can an agent run without a window?**
Yes: `autbot.exe headless`, or `autbot.exe mcp --headless`. Screenshots are rendered on request.

**Is the API safe to leave on?**
It accepts connections from your own machine only and has no password, so any local program can use it. It can
write scene and screenshot files to paths it is given and read glTF files. Start with `--no-api` if you do not
want it.

**Can several engines run at once?**
Yes, each on its own port: `--port 7778`.

## Content

**Can I import my own models?**
Yes: glTF 2.0 (`.gltf` or `.glb`). Geometry, vertex colours and material base colours are used. Textures,
animations and skins are not. See [SCENES.md](SCENES.md).

**Which scripting language is used?**
[Rhai](https://rhai.rs/book/), a small language with a Rust-like syntax that is embedded in the engine. See
[SCRIPTING.md](SCRIPTING.md).

**Is there an editor?**
No graphical editor. You build with the console, the API, or by editing scene JSON by hand. The intended
"editor" is an AI agent.

**Is there sound, multiplayer or physics?**
No sound, no networking. Physics is limited to the player: gravity, walking on terrain, and collision with tree
trunks, rocks and entities that have a collider.

## Development

**How do I build it?**
`cargo build --release` with Rust and the Microsoft C++ build tools installed. [BUILDING.md](BUILDING.md) has
the steps; `setup.bat` checks your machine.

**Where do I start reading the code?**
[ARCHITECTURE.md](ARCHITECTURE.md), then `src/engine.rs`.

**How do I measure performance?**
`autbot.exe bench --preset high --size 2560x1440 --frames 900`. See [PERFORMANCE.md](PERFORMANCE.md).

**How were the screenshots made?**
By the engine itself, with `docs\capture_screenshots.ps1`. They are unedited apart from JPEG compression.
