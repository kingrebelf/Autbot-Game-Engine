#!/usr/bin/env bash
# Autbot Engine launcher for macOS. Double-click in Finder to play.
# (Finder opens .command files in Terminal.) Linux users: run ./play.sh.
cd "$(dirname "$0")" || exit 1
AUTBOT_PAUSE=1 exec ./play.sh "$@"
