#!/usr/bin/env bash
# Autbot Engine - setup check for Linux and macOS (setup.bat / install.ps1 on Windows).
#
#   ./setup.sh            check only
#   ./setup.sh --build    check, then build after you confirm
#   ./setup.sh --build --yes
#
# This script never downloads or installs a tool. When something is missing it
# prints the exact command you need and stops. With --build it runs
# "cargo build --release" and copies the result to ./autbot next to play.sh.

cd "$(dirname "$0")" || exit 1
root="$(pwd)"
BUILD=0; YES=0
for a in "$@"; do
    case "$a" in
        --build|-Build|-b) BUILD=1 ;;
        --yes|-Yes|-y) YES=1 ;;
        *) echo "unknown option: $a"; exit 2 ;;
    esac
done

missing=0
ok()   { printf '  \033[32m[ok]\033[0m      %s\n' "$1"; }
miss() { printf '  \033[31m[missing]\033[0m %s\n' "$1"; missing=$((missing + 1)); }
note() { printf '            %s\n' "$1"; }

os="$(uname -s)"
export PATH="$HOME/.cargo/bin:$PATH"

echo
echo "Autbot Engine setup check ($os)"
echo "folder: $root"
echo

# ---------------------------------------------------------------- prebuilt
echo "1. Prebuilt engine"
if [ -x "$root/autbot" ]; then
    ok "autbot is present. You can play now: ./play.sh"
    note "The steps below matter only if you want to build from source."
else
    note "autbot is not in this folder. Either download a release build for your"
    note "system and put autbot here, or build it from source (steps 2 to 4)."
fi
echo

# ---------------------------------------------------------------- rust
echo "2. Rust toolchain (rustup, cargo, rustc)"
if command -v cargo >/dev/null 2>&1 && command -v rustc >/dev/null 2>&1; then
    ver="$(rustc --version)"
    ok "$ver"
    minor="$(echo "$ver" | sed -n 's/^rustc 1\.\([0-9]*\).*/\1/p')"
    if [ -n "$minor" ] && [ "$minor" -lt 88 ]; then
        miss "Rust 1.88 or newer is needed. Update with:  rustup update stable"
    fi
else
    miss "Rust is not installed (cargo / rustc not found)."
    note "Install it, then open a new terminal and run this script again:"
    note "    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
fi
echo

# ---------------------------------------------------------------- c toolchain
echo "3. C compiler and linker"
if [ "$os" = "Darwin" ]; then
    if xcode-select -p >/dev/null 2>&1; then
        ok "Xcode command line tools: $(xcode-select -p)"
    else
        miss "Xcode command line tools were not found."
        note "Install them with:  xcode-select --install"
    fi
else
    if command -v cc >/dev/null 2>&1; then
        ok "C compiler: $(command -v cc)"
    else
        miss "No C compiler / linker (cc) was found."
        note "Debian/Ubuntu:  sudo apt install build-essential pkg-config"
        note "Fedora:         sudo dnf install gcc pkgconf-pkg-config"
        note "Arch:           sudo pacman -S base-devel"
    fi
    # gamepad support links against libudev, sound against ALSA
    if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists libudev alsa 2>/dev/null; then
        ok "libudev and ALSA (gamepads and sound)"
    else
        miss "libudev or ALSA development files (for gamepads and sound) were not found."
        note "Debian/Ubuntu:  sudo apt install libudev-dev libasound2-dev pkg-config"
        note "Fedora:         sudo dnf install systemd-devel alsa-lib-devel pkgconf-pkg-config"
        note "Arch:           sudo pacman -S systemd-libs alsa-lib pkgconf"
    fi
fi
echo

# ---------------------------------------------------------------- gpu
echo "4. Graphics"
if [ "$os" = "Darwin" ]; then
    gpu="$(system_profiler SPDisplaysDataType 2>/dev/null | sed -n 's/^ *Chipset Model: //p' | head -1)"
    [ -n "$gpu" ] && ok "$gpu"
    if system_profiler SPDisplaysDataType 2>/dev/null | grep -q "Metal"; then
        ok "Metal is supported"
    fi
    note "The engine draws with Metal. Apple Silicon (M1 or newer) is recommended."
else
    if command -v vulkaninfo >/dev/null 2>&1; then
        dev="$(vulkaninfo --summary 2>/dev/null | sed -n 's/^ *deviceName *= *//p' | head -3 | paste -sd ',' -)"
        if [ -n "$dev" ]; then ok "Vulkan devices: $dev"; else miss "vulkaninfo found no Vulkan device."; note "Install your GPU's Vulkan driver (see below)."; fi
    elif icds="$(ls /usr/share/vulkan/icd.d/*.json /etc/vulkan/icd.d/*.json 2>/dev/null)"; [ -n "$icds" ]; then
        # ls fails if either folder is empty, so judge by what it printed, not its exit code.
        ok "A Vulkan driver is installed ($(echo "$icds" | xargs -n1 basename | paste -sd ' ' -))"
    else
        miss "No Vulkan driver was found."
        note "The engine draws with Vulkan on Linux. Install the driver for your GPU:"
        note "  AMD / Intel (Debian/Ubuntu):  sudo apt install mesa-vulkan-drivers"
        note "  NVIDIA: the proprietary driver includes Vulkan (e.g. sudo ubuntu-drivers install)"
        note "  Fedora: sudo dnf install mesa-vulkan-drivers   Arch: sudo pacman -S vulkan-radeon / vulkan-intel"
    fi
    if [ -z "$WAYLAND_DISPLAY" ] && [ -z "$DISPLAY" ]; then
        note "No desktop session found (DISPLAY / WAYLAND_DISPLAY are empty). Playing needs one;"
        note "'autbot headless' and 'autbot shot' work without it."
    fi
fi
echo

# ---------------------------------------------------------------- result
if [ "$missing" -gt 0 ]; then
    printf '\033[33m%s item(s) need attention. Nothing was installed or changed.\033[0m\n' "$missing"
    echo "Follow the instructions above, open a new terminal, and run this script again."
    exit 1
fi
printf '\033[32mEverything needed to build from source is present.\033[0m\n'

if [ "$BUILD" -eq 0 ]; then
    echo
    echo "To build now, run:   ./setup.sh --build"
    echo "or by hand:          cargo build --release && cp target/release/autbot ./autbot"
    exit 0
fi

echo
echo "Build step: 'cargo build --release' in $root"
echo "On the first run cargo downloads the Rust crates listed in Cargo.lock from crates.io"
echo "(about 300 packages) and compiles them. Expect a few minutes and roughly 1 GB in target/."
if [ "$YES" -eq 0 ]; then
    read -r -p "Continue? (y/N) " answer
    case "$answer" in y|Y|yes|YES) ;; *) echo "Cancelled. Nothing was built."; exit 0 ;; esac
fi
if ! cargo build --release; then
    echo "Build failed. See docs/BUILDING.md and docs/TROUBLESHOOTING.md."
    exit 1
fi
cp target/release/autbot ./autbot
echo
echo "Built target/release/autbot and copied it to ./autbot"
echo "Run ./play.sh to play."
