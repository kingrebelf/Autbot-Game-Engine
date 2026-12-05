# Building from source

<!-- UPDATE-AFTER-MERGE: the audit branch adds tests and CI. Add "Running the tests" (cargo test),
     the CI status and workflow file, any new crates and why, and re-check the build time, the
     dependency count and the minimum Rust version against the merged Cargo.toml / Cargo.lock. -->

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

### Let the script check for you

    setup.bat

`setup.bat` runs `install.ps1`, which checks for Rust, the MSVC host, the C++ build tools and lists your graphics
cards. For anything missing it prints the command to install it. It never installs or downloads anything itself.

    setup.bat -Build

does the same check and then, after asking for confirmation, runs `cargo build --release` and copies the result
to `autbot.exe` in the project folder, where `play.bat` expects it. Add `-Yes` to skip the question.

## Build

In the project folder:

    cargo build --release

The executable is `target\release\autbot.exe`. To use the launcher scripts, copy it next to them:

    copy target\release\autbot.exe autbot.exe

Then `play.bat`, or run it directly:

    target\release\autbot.exe

In Git Bash, add cargo to the path first if it is not found: `export PATH="$HOME/.cargo/bin:$PATH"`.

### What to expect

| | |
| --- | --- |
| First build | Cargo downloads about 380 crates (listed in `Cargo.lock`) from crates.io, then compiles them: a few minutes, depending on the CPU and connection. |
| Later builds | About a minute for a clean release build of the engine itself with dependencies cached; seconds for small changes. |
| Disk space | About 1 GB in `target\`. |
| Result | One executable of about 20 MB. Shaders and the help text are embedded; there are no data files to ship. |

`README.md` is compiled into the executable (its first 60 lines are what `autbot.exe help` prints), so
editing the README changes the build.

### Debug builds

`cargo build` (without `--release`) works but is too slow to play: procedural mesh generation, tile generation and
scripting are all CPU-heavy and unoptimised in debug mode. Use release builds for anything but debugging.

## Run without installing

Everything runs from the build folder. Useful checks after a build:

    target\release\autbot.exe shot --out test.png --size 1280x720
    target\release\autbot.exe bench --frames 300

The first writes one screenshot without opening a window; the second prints a frame time. If both work, the GPU
path is fine. See [TROUBLESHOOTING.md](TROUBLESHOOTING.md) otherwise.

## Project configuration

| File | Purpose |
| --- | --- |
| `Cargo.toml` | Package `autbot`, edition 2024, dependencies, release profile (`strip = true`, `codegen-units = 4`). |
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
