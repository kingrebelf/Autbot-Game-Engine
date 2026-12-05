#!/bin/bash
# usage: ./shot.sh name cam time [extra args]
n=$1; c=$2; t=$3; shift 3
timeout 120 ./target/release/autbot.exe shot --scene scenes/vertical_slice.json --preset high --size 1920x1080 --port 7800 --time $t --out screenshots/$n.png --cam $c "$@" 2>&1 | grep -i -E "error|panic" -A 20 | head -40
