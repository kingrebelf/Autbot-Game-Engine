#!/usr/bin/env bash
# Autbot Engine: a planet made from its seed by plates, rain and rivers. Double-click in Finder to play.
# Linux: ./play.sh --scene scenes/genesis.json
cd "$(dirname "$0")" || exit 1
AUTBOT_PAUSE=1 exec ./play.sh --scene scenes/genesis.json "$@"
