# Building from source

## Contents

- [Supported platforms](#supported-platforms)
- [What you need (Windows)](#what-you-need-windows)
- [Get the source](#get-the-source)
- [Build](#build)
- [Tests](#tests)
- [Continuous integration](#continuous-integration)
- [Project configuration](#project-configuration)
- [Logging](#logging)
- [Linux and macOS notes (unverified)](#linux-and-macos-notes-unverified)

## Supported platforms

| Platform | Status |
| --- | --- |
| Windows 10 / 11, x64, MSVC toolchain | Built and tested. This is the only verified platform. |
| Windows with the GNU toolchain (`x86_64-pc-windows-gnu`) | Not tested for this version. |
| Linux, macOS | **Untested.** The code has no Windows-specific parts and all dependencies are cross-platform (wgpu supports Vulkan and Metal), so it may build and run, but nobody has checked. The `.bat` and `.ps1` helper scripts are Windows-only. |

## What you need (Windows)

1. **Rust**, stable channel, version 1.88 or newer, with the default host `x86_64-pc-windows-msvc`.
   The project is developed with Rust 1.100. Install it with [rustup](https://rustup.rs):

       winget install --id Rustlang.Rustup -e

   or download and run `rustup-init.exe` from https://rustup.rs and accept the defaults.

2. **Microsoft C++ build tools** (the MSVC linker and the Windows SDK). Rust on Windows needs them to link.
   Install "Build Tools for Visual Studio" and select the workload **Desktop development with C++**:

       winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"

   or download the installer from https://visualstudio.microsoft.com/visual-cpp-build-tools/ and tick that workload.
   A full Visual Studio installation with the same workload also works.

3. **A GPU and driver** with DirectX 12 or Vulkan support, to run the result.

No other tools, SDKs or assets are required. Open a **new** terminal after installing so the tools are on the `PATH`.

## Get the source

    git clone https://github.com/kingrebelf/Autbot-Game-Engine.git
    cd Autbot-Game-Engine

The repository is private at the time of writing, so you need access to it.

### Let the script check for you

    setup.bat

`setup.bat` runs `install.ps1`, which checks for Rust, the MSVC host, the C++ build tools and lists your graphics
cards. For anything missing it prints the command to install it. It never installs or downloads anything itself.

    setup.bat -Build

does the same check and then, after asking for confirmation, runs `cargo build --release` and copies the result
to `autbot.exe` in the project folder. Add `-Yes` to skip the question.

## Build

In the project folder:

    cargo build --release

The executable is `target\release\autbot.exe`. `Play Autbot.bat` finds it there (or as `autbot.exe` in the
project folder) and builds it itself if neither exists. Or run it directly:

    target\release\autbot.exe

In Git Bash, add cargo to the path first if it is not found: `export PATH="$HOME/.cargo/bin:$PATH"`.

### What to expect

| | |
| --- | --- |
| First build | Cargo downloads about 380 crates (listed in `Cargo.lock`) from crates.io, then compiles them: a few minutes, depending on the CPU and connection. |
| Later builds | About a minute for a clean release build of the engine itself with dependencies cached; seconds for small changes. |
| Disk space | About 1 GB in `target\`. |
| Result | One executable of about 22 MB. Shaders and the help text are embedded; there are no data files to ship. |

### Debug builds

`cargo build` (without `--release`) works but is too slow to play: procedural mesh generation, tile generation and
scripting are all CPU-heavy and unoptimised in debug mode. Use release builds for anything but debugging.

## Run without installing

Everything runs from the build folder. Useful checks after a build:

    target\release\autbot.exe shot --out test.png --size 1280x720
    target\release\autbot.exe bench --frames 300

The first writes one screenshot without opening a window; the second prints a frame time. If both work, the GPU
path is fine. See [TROUBLESHOOTING.md](TROUBLESHOOTING.md) otherwise.

## Tests

    cargo test --release

runs the unit tests (about 90: noise and placement stability, terrain recipes, the universe model, settings,
scene loading, the tool registry, the request envelope) and the command-line tests in `tests/cli.rs`. Use
`--release`: the generators are slow in debug builds.

Tests that need a graphics card (starting the engine, rendering, a round trip through the API) are skipped
unless you ask for them:

    set AUTBOT_GPU_TESTS=1
    cargo test --release

A smoke test calls every tool with valid and invalid arguments over both transports. It needs Python 3 and
nothing else. For `http`, start an engine on a spare port first; `mcp` starts its own:

    target\release\autbot.exe headless --port 7790
    python tests\agent_smoke.py http --port 7790
    python tests\agent_smoke.py mcp --port 7791

One test compares `docs/tools-reference.md` with the output of `autbot tools --markdown`. After changing a
tool, regenerate the file:

    target\release\autbot.exe tools --markdown > docs\tools-reference.md

Lint with the same exception the CI uses:

    cargo clippy --release --all-targets -- -A clippy::approx_constant

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request, on a hosted Windows runner: release build,
`cargo test --release` and clippy, all with `--locked`. Hosted runners have no graphics card, so the GPU tests
only run in an optional second job on a self-hosted runner, enabled by setting the repository variable
`AUTBOT_GPU_RUNNER` to `true`.

## Project configuration

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Package `autbot`, edition 2024, dependencies, release profile (`strip = true`, `codegen-units = 4`). The licence is the Autbot Engine License, MIT with a splash screen condition (`license-file = "LICENSE"`). |
| `Cargo.lock` | Exact dependency versions. Committed, so builds are reproducible. |
| `rust-toolchain.toml` | Selects the stable toolchain. |
| `.cargo/config.toml` | Empty apart from a comment; no custom linker or target is configured. |
| `.gitattributes`, `.editorconfig` | Line endings (LF in the repository, CRLF for `.bat` / `.ps1`) and editor defaults. |

### Dependencies

| Crate | Used for |
| --- | --- |
| `wgpu` | GPU access (Vulkan, DirectX 12, Metal) |
| `winit` | Window and input |
| `glam` | Vector and matrix maths |
| `bytemuck` | Casting structs to bytes for GPU buffers |
| `rayon`, `crossbeam-channel` | Worker threads and channels |
| `rhai` | Scripting language |
| `gltf` | glTF / GLB import |
| `image` | PNG output for screenshots |
| `font8x8` | HUD and console font |
| `serde`, `serde_json` | Settings, scenes, API messages |
| `tiny_http` | Local HTTP server for the agent API |
| `pollster` | Blocking on wgpu's async start-up calls |
| `anyhow`, `log`, `env_logger` | Errors and logging |

## Logging

The engine logs to the terminal. The default level is `info` for the engine and `warn` for the graphics stack.
Set the `RUST_LOG` environment variable for more:

    set RUST_LOG=debug
    target\release\autbot.exe

To see graphics-layer detail, use `RUST_LOG=info,wgpu_core=info,wgpu_hal=info`.

## Linux and macOS notes (unverified)

If you try it:

    cargo build --release
    ./target/release/autbot shot --out test.png

On Linux, winit and wgpu usually need the development packages for your windowing system (X11 or Wayland) and a
Vulkan driver. Please report what you find; see [CONTRIBUTING.md](../CONTRIBUTING.md).
