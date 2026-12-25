#!/bin/bash
# bench.sh PAIRS OLD NEW SRC: frame times of the two builds in turn for each bench scene, 2560x1440 high (GPU 2)
export DRI_PRIME='pci-0000_84_00_0!' MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE=1
H=$(cd "$(dirname "$0")" && pwd); cd "$4"
for i in $(seq $1); do for s in none fires boom near; do for b in old new; do
  x=$2; [ $b = new ] && x=$3
  echo "== $s $b"; AUTBOT_CACHE_DIR=$H/../../../cache-bench-$b flock ~/gpu2.lock timeout 600 $x bench --scene $H/bench_$s.json --size 2560x1440 --frames 400 --preset high --no-api --path ahead --speed 0.05 --cam 60,53,1.8,0,4 --out /tmp/fxb_${s}_$b.png 2>&1 | grep -E "^bench|particles|gpu|cpu"
done; done; done
