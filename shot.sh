#!/bin/bash
# usage: ./shot.sh name cam time [extra args]
n=$1; c=$2; t=$3; shift 3
EXE=./target/release/autbot; [ -x "$EXE" ] || EXE=./target/release/autbot.exe
TO=(); command -v timeout >/dev/null && TO=(timeout 180)   # macOS has no timeout unless coreutils is installed
"${TO[@]}" $EXE shot --scene scenes/vertical_slice.json --preset high --size 1920x1080 --port 7800 --time $t --out screenshots/$n.png --cam $c "$@" 2>&1 | grep -i -E "error|panic|rendered" -A 25 | head -50
