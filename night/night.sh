#!/usr/bin/env bash
D=/mnt/raid0/abx/night; cd $D; R=/mnt/raid0/abx/nature-r/dea54389
(cd $R; exec ~/gpu-run.sh ./autbot headless --scene /mnt/raid0/abx/wet/city-saved.json --port 7992 --preset high --no-audio --set city_life=0 --set time_scale=0 > $D/prep.txt 2>&1) &
until grep -q 'engine ready' prep.txt 2>/dev/null; do sleep 2; done; sleep 10
python3 ~/judge/find_shops.py 7992 300 2600 > shops.txt 2>&1; python3 prep.py > prep.out 2>&1
for p in $(pgrep -f 'autbot headless .*--port 7992'); do kill $p; done
echo done > prepared
