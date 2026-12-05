# Contributing

Thank you for looking. This page explains how to report problems and how to make changes that fit the project.

<!-- UPDATE-AFTER-MERGE: the audit branch adds automated tests and CI. Add `cargo test` (and any
     lint or format check CI enforces) to "Before you commit", and link the workflow file.
     Also update the licence note below once the owner has chosen a licence. -->

**Licence note.** The project has no licence yet. Until one is added, please open an issue before sending
substantial code, so the terms your contribution would be under are clear first.

## Reporting a problem

Include:

- what you ran (the full command line) and what you expected;
- the complete terminal output; it names the GPU, the graphics backend and the driver;
- your Windows version;
- for visual problems, a screenshot (`F2` in the game, or `autbot.exe shot --out problem.png --cam x,z,h,yaw,pitch`)
  together with the position (`pos` in the console) and the seed if you changed it.

Reports from Linux and macOS are especially useful, because those platforms are untested.

## Setting up

See [docs/BUILDING.md](docs/BUILDING.md). In short: install Rust and the Microsoft C++ build tools
(`setup.bat` checks both), then `cargo build --release`.

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing engine code.

## Rules the code relies on

1. **World functions exist twice.** `src/noise.rs` (CPU) and the first part of `shaders/common.wgsl` (GPU) must
   compute the same values. Change both together, line for line, or the terrain you see and the terrain you walk
   on will disagree.
2. **One command path.** Console commands, JSON-RPC methods and MCP tools all go through `src/engine.rs`. A new
   capability should be reachable from all three, and listed in the output of `describe`.
3. **No asset files.** Meshes, materials and the world are generated in code. Do not add binary assets to the
   repository. Example assets must be produced by a script that is committed with them.
4. **Performance is a feature.** The `high` preset should stay near 120 fps at 2560 x 1440 on the reference
   hardware. Put expensive features behind a setting or a higher preset, and measure before and after
   ([docs/PERFORMANCE.md](docs/PERFORMANCE.md)).
5. **Everything stays local.** The API server binds to `127.0.0.1` only. The engine makes no outgoing connections.

## Before you commit

    cargo build --release
    target\release\autbot.exe shot --out test.png --port 7790
    target\release\autbot.exe bench --frames 300

- The build must pass without new warnings.
- The engine must start and render: look at `test.png`.
- If you touched rendering, streaming or world generation, compare the benchmark with a run from before your
  change.
- If you touched the API or scripting, run `examples\agent_playtest.ps1` against a headless engine; it must end
  with all checks passing.
- Use a port other than 7777 for test instances if you also have a game running.

## Documentation

Documentation is part of the change:

- A new or changed console command: [docs/PLAYING.md](docs/PLAYING.md), and the summary in `README.md`.
- A new or changed API method or MCP tool: [docs/AGENT_API.md](docs/AGENT_API.md), and `AGENTS.md` if agents need
  to know about it up front.
- A new setting or preset: [docs/SETTINGS.md](docs/SETTINGS.md).
- A change to the scene format: [docs/SCENES.md](docs/SCENES.md).
- A user-visible change of any kind: a line in `CHANGELOG.md`.

Things to know:

- `AGENTS.md` and `CLAUDE.md` must stay identical. Edit one and copy it over the other.
- The first 60 lines of `README.md` are compiled into the executable and printed by `autbot.exe help`. Keep them
  readable as plain text in a terminal, and rebuild after editing them.
- Write for two readers: someone who has never programmed, and an AI agent that takes every sentence literally.
  State what the engine does today. Planned features belong under "Roadmap" in the README, nowhere else.
- Only document behaviour you have run. If the engine does something surprising, document the surprise and report it.
- Regenerate the images after visual changes: `powershell -ExecutionPolicy Bypass -File docs\capture_screenshots.ps1`.

## Style

- Rust: format with `cargo fmt`; follow the patterns of the file you are in.
- Text files use LF line endings, except `.bat` and `.ps1` (CRLF); `.gitattributes` and `.editorconfig` enforce this.
- Commit messages: a short imperative subject line ("Add river foam"), then a body that says why if it is not obvious.
  One topic per commit.
