# Building from source

## Contents

- [Supported platforms](#supported-platforms)
- [What you need (Windows)](#what-you-need-windows)
- [What you need (Linux)](#what-you-need-linux)
- [What you need (macOS)](#what-you-need-macos)
- [Get the source](#get-the-source)
- [Build](#build)
- [Tests](#tests)
- [Continuous integration](#continuous-integration)
- [Project configuration](#project-configuration)
- [Release packages](#release-packages)
- [Logging](#logging)

## Supported platforms

| Platform | Graphics API | Status |
| --- | --- | --- |
| Windows 10 / 11, x64, MSVC toolchain | DirectX 12 or Vulkan | Built, tested and linted by CI on every push. Played and benchmarked on an RTX 4090. |
| Linux x64 (X11 or Wayland) | Vulkan | Built, tested and linted by CI on every push (Ubuntu). Built, all tests including the GPU tests passed, rendered and benchmarked on Ubuntu 26.04 with an NVIDIA V100S (driver 580). Not yet played in a desktop window. |
| macOS 11 or newer, Apple Silicon and Intel | Metal | Built, tested and linted by CI on every push (Apple Silicon runner). Release packages hold one universal binary. Not yet played on a real Mac. |
| Windows with the GNU toolchain (`x86_64-pc-windows-gnu`) | | Compiles (used for cross-builds from Linux); not part of CI. |

The engine code has no platform-specific parts apart from small differences in its error messages: winit opens the
window and wgpu picks the graphics API. The launchers differ per system:

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Play | `Play Autbot.bat` | `./play.sh` | `Play Autbot.command` (double-click) or `./play.sh` |
| Check what is installed | `setup.bat` | `./setup.sh` | `./setup.sh` |
| Benchmark | `bench.bat` | `./bench.sh` | `./bench.sh` |
| Engine program | `autbot.exe` | `autbot` | `autbot` |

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

## What you need (Linux)

1. **Rust**, stable, 1.88 or newer: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
2. **A C compiler and linker:** `sudo apt install build-essential pkg-config` (Debian, Ubuntu),
   `sudo dnf install gcc pkgconf-pkg-config` (Fedora) or `sudo pacman -S base-devel` (Arch).
   No X11 or Wayland development packages are needed: winit loads those libraries when the game starts.
   **libudev and ALSA** for gamepads and sound: `sudo apt install libudev-dev libasound2-dev` (Debian, Ubuntu),
   `sudo dnf install systemd-devel alsa-lib-devel` (Fedora), `sudo pacman -S alsa-lib` (Arch). PulseAudio and
   PipeWire desktops play through their ALSA plug-in.
3. **A Vulkan driver** to run the result. NVIDIA's proprietary driver includes Vulkan; for AMD and Intel install
   Mesa's (`sudo apt install mesa-vulkan-drivers`). `vulkaninfo --summary` (package `vulkan-tools`) should list
   your graphics card. A desktop session (X11 or Wayland) is needed to play; `autbot headless` and `autbot shot`
   run without one.

With several graphics cards (a GPU server, for example) the engine uses the first high-performance one. To pick
another, use the Vulkan device-select layer with the card's PCI address (`MESA_VK_DEVICE_SELECT=list ./autbot`
lists them):

    DRI_PRIME=pci-0000_0a_00_0 MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE=1 ./autbot shot --out a.png

Software Vulkan (lavapipe / llvmpipe) starts too (the plant lists shrink to its 128 MB buffer limit), but draws far too slowly to play.

## What you need (macOS)

1. **Xcode command line tools** (the linker): `xcode-select --install`
2. **Rust**, stable, 1.88 or newer: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
3. **macOS 11 or newer.** The engine draws with Metal. Apple Silicon (M1 or newer) is recommended; Intel Macs with
   a Metal GPU work at lower quality presets.

Notes for Mac players: hold `fn` for the `F1`-`F12` keys on a laptop keyboard (`H` and `T` also open the controls
and the console). Downloaded release packages are not notarised, so run `xattr -dr com.apple.quarantine .` in the
unpacked folder once, or right-click `Play Autbot.command` and choose Open.

## Get the source

    git clone https://github.com/kingrebelf/Autbot-Game-Engine.git
    cd Autbot-Game-Engine

The repository is private at the time of writing, so you need access to it.

### Let the script check for you

    setup.bat            (Windows)
    ./setup.sh           (Linux, macOS)

`setup.bat` runs `install.ps1`, which checks for Rust, the MSVC host, the C++ build tools and lists your graphics
cards. For anything missing it prints the command to install it. It never installs or downloads anything itself.

    setup.bat -Build

does the same check and then, after asking for confirmation, runs `cargo build --release` and copies the result
to `autbot.exe` in the project folder. Add `-Yes` to skip the question.

`./setup.sh` does the same on Linux and macOS: it checks Rust, the C linker (Xcode command line tools on a Mac)
and the graphics driver. `./setup.sh --build` builds after asking and copies the result to `./autbot`; add
`--yes` to skip the question.

## Build

In the project folder:

    cargo build --release

The executable is `target\release\autbot.exe` on Windows and `target/release/autbot` on Linux and macOS. The
launchers (`Play Autbot.bat`, `play.sh`, `Play Autbot.command`) find it there (or next to themselves as `autbot.exe`
or `autbot`) and build it themselves if neither exists. Or run it directly:

    target\release\autbot.exe      (Windows)
    ./target/release/autbot        (Linux, macOS)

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

    set AUTBOT_GPU_TESTS=1                (Windows cmd)
    cargo test --release

    AUTBOT_GPU_TESTS=1 cargo test --release   (Linux, macOS)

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

`.github/workflows/ci.yml` runs on every push and pull request, on hosted Windows, Linux (Ubuntu) and macOS (Apple
Silicon) runners: release build, `cargo test --release`, clippy, all with `--locked`, then a syntax and
executable-bit check of the shell launchers and a quick run of `autbot version` and `autbot tools`. Hosted runners
have no usable graphics card, so the GPU tests only run in an optional second job on a self-hosted runner (labels
`self-hosted` and `gpu`, any system), enabled by setting the repository variable `AUTBOT_GPU_RUNNER` to `true`.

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
| `fontdue` | Reads the interface fonts (Inter, JetBrains Mono in `assets/fonts/`) into the text atlas |
| `serde`, `serde_json` | Settings, scenes, API messages |
| `tiny_http` | Local HTTP server for the agent API |
| `pollster` | Blocking on wgpu's async start-up calls |
| `anyhow`, `log`, `env_logger` | Errors and logging |

## Release packages

`.github/workflows/release.yml` builds a ready-to-play package for each system:

| Package | Contents |
| --- | --- |
| `AutbotEngine-windows-x64.zip` | `autbot.exe`, the `.bat` launchers and `install.ps1` |
| `AutbotEngine-linux-x64.tar.gz` | `autbot`, `play.sh`, `setup.sh`, `bench.sh` |
| `AutbotEngine-macos-universal.tar.gz` | one `autbot` for Apple Silicon and Intel (built for macOS 11+, ad-hoc signed), `Play Autbot.command`, the shell launchers |

Each also holds `scenes/`, `docs/`, the README, licence and agent briefings. Shaders are compiled into the program.

- **Make a release:** `git tag v0.2.0 && git push origin v0.2.0`. The packages are attached to a new GitHub release.
- **Just the packages:** Actions > Release > Run workflow. They appear as downloads on the workflow run.

## Logging

The engine logs to the terminal. The default level is `info` for the engine and `warn` for the graphics stack.
Set the `RUST_LOG` environment variable for more:

    set RUST_LOG=debug
    target\release\autbot.exe

To see graphics-layer detail, use `RUST_LOG=info,wgpu_core=info,wgpu_hal=info`.
