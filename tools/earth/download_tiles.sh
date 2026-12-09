#!/bin/bash
# Download the 1024 AWS Terrain Tiles (Terrarium, zoom 5) into the folder given (default ./tiles). The ecoregions:
# https://storage.googleapis.com/teow2016/Ecoregions2017.zip (unzip next to them).
# download terrarium zoom-5 tiles
mkdir -p "${1:-tiles}" && cd "${1:-tiles}" || exit 1
for x in $(seq 0 31); do for y in $(seq 0 31); do
  f=5_${x}_${y}.png; [ -s $f ] || echo "https://elevation-tiles-prod.s3.amazonaws.com/terrarium/5/$x/$y.png $f"
done; done | xargs -P 8 -n 2 sh -c 'curl -s -o "$1" "$0"'
ls | wc -l
