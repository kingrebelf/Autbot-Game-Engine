#!/usr/bin/env bash
# Timed fly-through at 1440p, high then ultra. Linux and macOS (bench.bat on Windows).
cd "$(dirname "$0")" || exit 1
EXE=""
if [ -x target/release/autbot ]; then EXE=target/release/autbot
elif [ -x autbot ]; then EXE=./autbot
else echo "autbot was not found. Run ./play.sh once to build it."; exit 1; fi
echo "=== high preset, 2560x1440 ==="
"$EXE" bench --preset high --size 2560x1440 --frames 900
echo "=== ultra preset, 2560x1440 ==="
"$EXE" bench --preset ultra --size 2560x1440 --frames 900
