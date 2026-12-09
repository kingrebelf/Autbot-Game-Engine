#!/usr/bin/env bash
# Autbot Engine: the Earth at its real size, with ten major cities. Double-click in Finder to play.
# Linux: ./play.sh --scene scenes/earth.json
cd "$(dirname "$0")" || exit 1
AUTBOT_PAUSE=1 exec ./play.sh --scene scenes/earth.json "$@"
