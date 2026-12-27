#!/usr/bin/env bash
# Autbot Engine: one present-day world, with three cities and five towns joined by highways and a railway.
# Double-click in Finder to play. Linux: ./play.sh --scene scenes/modern_world.json
# Building it takes many minutes, so a ready-built copy (scenes/modern_world_built.json, made with
# "save scenes/modern_world_built.json" on the console) is opened when it is there.
cd "$(dirname "$0")" || exit 1
WORLD=scenes/modern_world.json
[ -f scenes/modern_world_built.json ] && WORLD=scenes/modern_world_built.json
AUTBOT_PAUSE=1 exec ./play.sh --scene "$WORLD" "$@"
