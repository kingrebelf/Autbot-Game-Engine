# Contributing

Thank you for looking. This page explains how to report problems and how to make changes that fit the project.

**Licence.** The project is under the Autbot Engine License, MIT with a splash screen condition (see [LICENSE](LICENSE)). By contributing you agree that your
contribution is published under the same licence.

## Reporting a problem

Include:

- what you ran (the full command line) and what you expected;
- the complete terminal output; it names the GPU, the graphics backend and the driver;
- `autbot_crash.log` if the engine stopped;
- your Windows version;
- for visual problems, a screenshot (`F2` in the game, or `autbot.exe shot --out problem.png --cam x,z,height,yaw,pitch`)
  together with the output of `pos` in the console (body, position, latitude and longitude) and the seed if you
  changed it.

Check [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md#known-problems) first: known faults are listed there.

Reports from Linux and macOS are especially useful, because those platforms are untested.

## Setting up

See [docs/BUILDING.md](docs/BUILDING.md). In short: install Rust and the Microsoft C++ build tools
(`setup.bat` checks both), then `cargo build --release`.

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing engine code.

## Rules the code relies on

1. **The generator exists twice.** `src/procgen.rs` (CPU) and `shaders/planet.wgsl` (GPU) must compute the same
   values. Change both together, or the terrain you see and the terrain you walk on will disagree. The unit
   tests pin exact noise values: the generator is the save format, and changing its output moves every hill
   and tree in every saved scene.
2. **One tool table.** Everything an agent can call is declared once in `src/tools.rs`; HTTP, MCP, `describe`
   and the generated reference all read that table. Add a tool there, not in a transport.
3. **No asset files.** Meshes, textures and the world are generated in code. Do not add binary assets to the
   repository. Example assets must be produced by a script that is committed with them.
4. **Performance is a feature.** The `high` preset runs at about 7 ms per frame at 2560 x 1440 on the reference
   hardware (RTX 4090). Put expensive features behind a setting or a higher preset, and measure before and after
   ([docs/PERFORMANCE.md](docs/PERFORMANCE.md)).
5. **Everything stays local.** The API server binds to `127.0.0.1` only. The engine makes no outgoing connections.
6. **Positions are f64 until the GPU.** Simulation code works in body-fixed f64 frames; only camera-relative
   values are converted to f32 ([docs/UNIVERSE.md](docs/UNIVERSE.md#why-f64-and-the-floating-origin)).

## Before you commit

    cargo build --release
    cargo test --release
    cargo clippy --release --all-targets -- -A clippy::approx_constant
    target\release\autbot.exe shot --out test.png
    target\release\autbot.exe bench --frames 300

- The build, the tests and clippy must pass; the CI (`.github/workflows/ci.yml`) runs the same three on every push.
- The engine must start and render: look at `test.png`.
- If you have a graphics card, also run the GPU tests: `set AUTBOT_GPU_TESTS=1`, then `cargo test --release`.
- If you touched rendering, streaming or world generation, compare the benchmark with a run from before your
  change.
- If you touched a tool or scripting, run `python tests\agent_smoke.py http --port N` against a headless engine
  started with `--port N`, and regenerate the reference:
  `target\release\autbot.exe tools --markdown > docs\tools-reference.md` (a test fails if it is stale).
- Use a port other than 7777 for test instances if you also have a game running.

## Documentation

Documentation is part of the change:

- A new or changed console command: [docs/PLAYING.md](docs/PLAYING.md), and the summary in `README.md`.
- A new or changed tool: its entry in `src/tools.rs` is its reference (regenerate `docs/tools-reference.md`);
  add it to [docs/AGENT_API.md](docs/AGENT_API.md) if it needs explaining, and to `AGENTS.md` if agents need to
  know about it up front.
- A new setting or preset: [docs/SETTINGS.md](docs/SETTINGS.md).
- A change to the scene format: [docs/SCENES.md](docs/SCENES.md).
- A user-visible change of any kind: a line in `CHANGELOG.md`.

Things to know:

- `AGENTS.md` and `CLAUDE.md` must stay identical. Edit one and copy it over the other.
- `docs/tools-reference.md` is generated. Do not edit it by hand.
- Write for two readers: someone who has never programmed, and an AI agent that takes every sentence literally.
  State what the engine does today.
- Only document behaviour you have run. If the engine does something surprising, document the surprise and report it.
- Regenerate the images after visual changes: `powershell -ExecutionPolicy Bypass -File docs\capture_screenshots.ps1`
  (add `-Only name,name` for single pictures), and look at each one.

## Style

- Rust: format with `cargo fmt`; follow the patterns of the file you are in.
- Text files use LF line endings, except `.bat` and `.ps1` (CRLF); `.gitattributes` and `.editorconfig` enforce this.
- Commit messages: a short imperative subject line ("Add river foam"), then a body that says why if it is not obvious.
  One topic per commit.
