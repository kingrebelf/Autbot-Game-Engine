# Frequently asked questions

## General

**What is Autbot Engine?**
A small open-world game engine written in Rust. It generates a star system with forested planets from a
description and a seed, lets a person walk, fly and orbit through it, and lets programs (AI agents in particular)
inspect and change the same world through a local API.

**Is it a game?**
Not yet. It is an engine with a world and a first-person controller. There are no goals, enemies or inventory.
You can explore, build with console commands, and script behaviour.

**How finished is it?**
Version 0.1.0. The parts described in these documents work and were tested, but file formats and the API can
still change. What is missing is listed in the [README](../README.md#not-in-this-build), and known faults in
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).

**What do I need to run it?**
Windows 10 or 11 and a graphics card with a current driver supporting DirectX 12 or Vulkan. The launcher picks a
quality level for your card on the first start. The only machine it has been measured on is a high-end desktop
(RTX 4090); there are no measured minimum requirements.

**Does it run on Linux or macOS?**
Unknown. Nothing in the code is Windows-specific, but only Windows has been built and tested. See
[BUILDING.md](BUILDING.md#linux-and-macos-notes-unverified).

**Does it need the internet?**
No. Building from source downloads Rust crates once. The engine itself makes no network connections; its API
server listens only on your own machine (`127.0.0.1`).

**What licence is it under?**
The Autbot Engine License, which is MIT plus one condition: you may use, change and redistribute it, including
commercially, as long as the copyright notice stays and every game made with it opens with the unchanged
"Made with Autbot" splash screen. The Autbot name and logo stay Autbot's. See [LICENSE](../LICENSE) and
[BRANDING.md](../BRANDING.md). Other terms (for example a game without the splash) need written permission.

## The world

**How big is the world?**
A star system. The home planet Terra has a radius of 320 km (about 1.3 million square kilometres of surface), its
moon Selene 60 km, and the desert planet Rust 192 km. The home planet's radius is a setting, and more bodies can
be added with `define_body`. See [UNIVERSE.md](UNIVERSE.md).

**Why are the planets so small?**
So that everything is reachable: orbit is half a minute of flying away and the curve of the planet is visible
from a mountain. Real-size planets are within the range of the settings (`planet_radius` up to 100,000 km) but
have not been tested.

**Where is the world stored?**
Nowhere. Terrain, rivers and every tree are computed from recipes and seeds when needed; models and textures are
generated when the engine starts. The executable is about 22 MB and has no data files. See [PROCGEN.md](PROCGEN.md).

**How many trees are there?**
They exist as a rule, not as data, so there is no stored count. Around the camera about 1.2 million plants are
loaded on the high preset and about 10 million on extreme.

**Will I see the same world as someone else?**
Yes, with the same seed and universe. `seed 42` in the console gives a different one.

**Can I change the terrain?**
In two ways. Whole planets are shaped by a terrain recipe of noise layers that you can replace
([PROCGEN.md](PROCGEN.md)). Single places are changed with circular edits: `flatten`, `raise` and `clear` in the
console, or `edit_terrain` through the API. There is no free-form sculpting and there are no caves.

**Can I go to space?**
Yes. Fly up (`F`, then hold `Space` and `Shift`), or type `orbit` in the console. `goto Selene` takes you to the
moon. See [PLAYING.md](PLAYING.md#to-orbit-the-moon-and-other-planets).

**Is my progress saved?**
Your settings are (in `autbot_settings.json`). The world is only saved when you save a scene: `save my.json` in
the console. Start with `--scene my.json` to continue.

**Why is the sky black on the moon?**
Selene has no atmosphere. Each body has its own atmosphere strength.

## Agents

**What can an AI agent do in the engine?**
Everything a player can, and more: move and look, take screenshots from any place including orbit, query the
terrain, edit it, define planets, place and remove objects, attach scripts, change settings, save and compare
scenes, run scripted play-tests with pass/fail checks, and measure performance. There are 59 tools.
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
It accepts connections from your own machine only and refuses requests that come from web pages. It has no
password, so any local program can use it. It can write scene and image files to paths it is given and read
glTF files. Start with `--no-api` if you do not want it.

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
No sound, no networking. Physics is limited to the player: gravity towards the body you are on, walking,
swimming, orbiting, and collision with terrain, tree trunks, rocks and entities that have a collider.

## Development

**How do I build it?**
`cargo build --release` with Rust and the Microsoft C++ build tools installed. [BUILDING.md](BUILDING.md) has
the steps; `setup.bat` checks your machine.

**Where do I start reading the code?**
[ARCHITECTURE.md](ARCHITECTURE.md), then `src/engine.rs`.

**How do I measure performance?**
`autbot.exe bench --preset high --size 2560x1440 --frames 600`. See [PERFORMANCE.md](PERFORMANCE.md).

**Are there tests?**
Yes: `cargo test --release`, plus a smoke test of every agent tool. See [BUILDING.md](BUILDING.md#tests).

**How were the screenshots made?**
By the engine itself, with `docs\capture_screenshots.ps1`. They are unedited apart from JPEG compression.
