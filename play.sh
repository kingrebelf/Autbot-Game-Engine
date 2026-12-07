#!/usr/bin/env bash
# Autbot Engine launcher for Linux and macOS.
# Anything you add after the file name is passed to the engine, for example:
#     ./play.sh --preset ultra --windowed --size 1920x1080
cd "$(dirname "$0")" || exit 1

pause_on_error() {
    # Keep the window open when started by double-click (Play Autbot.command).
    if [ -n "$AUTBOT_PAUSE" ]; then read -r -p "Press Enter to close." _; fi
}

EXE=""
if [ -x "target/release/autbot" ]; then EXE="target/release/autbot"
elif [ -x "autbot" ]; then EXE="./autbot"
fi

if [ -z "$EXE" ]; then
    echo "Autbot has not been built yet."
    export PATH="$HOME/.cargo/bin:$PATH"
    if ! command -v cargo >/dev/null 2>&1; then
        echo
        echo "There is no autbot program here and the Rust build tools are not installed."
        echo "Either put a prebuilt autbot next to this file, or install Rust from"
        echo "https://rustup.rs and run this file again. ./setup.sh checks everything."
        pause_on_error; exit 1
    fi
    echo "Building it now. The first build takes a few minutes..."
    echo
    if ! cargo build --release; then
        echo
        echo "The build failed. The errors are above. ./setup.sh checks what is missing."
        pause_on_error; exit 1
    fi
    EXE="target/release/autbot"
fi

# First run: fullscreen, quality picked from the graphics card.
# After that the choices you make in the Esc menu are kept in autbot_settings.json.
FIRST=()
[ -f autbot_settings.json ] || FIRST=(--preset auto --fullscreen)
SCENE=()
# the start world: every biome in equal patches, with a town of each style near the spawn
[ -f scenes/vertical_slice.json ] && SCENE=(--scene scenes/vertical_slice.json)
[ -f scenes/showcase.json ] && SCENE=(--scene scenes/showcase.json)

echo "Starting Autbot Engine ($EXE)"
echo "  F1 or H = controls    Esc = menu    \` or T = console"
echo
"$EXE" play "${SCENE[@]}" "${FIRST[@]}" "$@"
code=$?
if [ $code -ne 0 ]; then
    echo
    echo "------------------------------------------------------------"
    echo "Autbot stopped with an error (code $code). The message above says why."
    echo
    echo "Things to try:"
    if [ "$(uname)" = "Darwin" ]; then
        echo "  - Autbot needs a Mac with Metal (any Mac from 2016 on, Apple Silicon is best)."
    else
        echo "  - Update your graphics driver. Autbot needs Vulkan (mesa-vulkan-drivers,"
        echo "    or the NVIDIA/AMD driver with Vulkan support)."
    fi
    echo "  - Start in a window at lower quality:"
    echo "        ./play.sh --windowed --preset low --size 1280x720"
    echo "  - Delete autbot_settings.json to go back to the default settings."
    [ -f autbot_crash.log ] && echo "  - Details of the last crash are in autbot_crash.log"
    echo "------------------------------------------------------------"
    pause_on_error
    exit 1
fi
