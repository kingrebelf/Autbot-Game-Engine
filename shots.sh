#!/bin/bash
# usage: shots.sh <tag> [which...]   Renders the comparison cameras into screenshots/after/<name>_<tag>.png
cd "$(dirname "$0")"
tag=$1; shift
EXE=./target/release/autbot; [ -x "$EXE" ] || EXE=./target/release/autbot.exe
shot() { # name scene time cam [extra]
  $EXE shot --scene $2 --preset high --size 1920x1080 --port 7802 --time $3 --out screenshots/after/$1_$tag.png --cam $4 ${5:-} 2>&1 | grep -E "error|panic|WARN|Validation" | head -5
}
for w in "$@"; do case $w in
  floor) shot floor scenes/vertical_slice.json 12 200,300,2,40,5;;
  camp) shot camp scenes/vertical_slice.json 12 10,-20,3,150,0;;
  aerial) shot aerial scenes/vertical_slice.json 12 0,0,400,30,-20;;
  golden) shot golden scenes/vertical_slice.json 18.6 200,300,2,250,8;;
  meadow) shot meadow scenes/vertical_slice.json 9 0,0,60,30,-8;;
  lineup) shot lineup scenes/species_lineup.json 11 -600,-845,9,0,3;;
  lineupL) shot lineupL scenes/species_lineup.json 11 -665,-860,8,0,6;;
  lineupR) shot lineupR scenes/species_lineup.json 11 -535,-860,8,0,6;;
  ground) shot ground scenes/species_lineup.json 11 -600,-855,1.3,0,-22;;
  down) shot down scenes/vertical_slice.json 12 203,304,0.5,40,-75;;
  trunk) shot trunk scenes/species_lineup.json 11 -710,-898.5,1.5,0,0;;
  birch) shot birch scenes/species_lineup.json 11 -666,-899.0,1.5,0,0;;
  pine) shot pine scenes/species_lineup.json 11 -578,-898.6,1.5,0,0;;
  leaves) shot leaves scenes/species_lineup.json 11 -706,-895,7,315,10;;
  fern) shot fern scenes/species_lineup.json 11 -612,-858.4,0.8,0,-25;;
  *) echo "unknown $w";;
esac; done
