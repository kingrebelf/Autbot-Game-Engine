#!/usr/bin/env bash
# Ground review cameras (eye height 1.7 m). Usage: ./ground_shots.sh <prefix> [names...]
# Sites come from `cargo test --release find_shot_sites -- --ignored --nocapture`.
p=$1; shift
declare -A CAM=(
  [forest_flat_45]="-653,-797,1.7,30,-45"  [forest_flat_5m]="-653,-797,1.7,30,-19"  [forest_flat_50m]="-653,-797,1.7,30,-2"
  [forest_slope_45]="-693,-797,1.7,23,-45" [forest_slope_5m]="-693,-797,1.7,23,-19" [forest_slope_50m]="-693,-797,1.7,23,-2"
  [meadow_flat_45]="-233,-797,1.7,60,-45"  [meadow_flat_5m]="-233,-797,1.7,60,-19"  [meadow_flat_50m]="-233,-797,1.7,60,-2"
  [meadow_slope_45]="-493,-797,1.7,-26,-45" [meadow_slope_5m]="-493,-797,1.7,-26,-19" [meadow_slope_50m]="-493,-797,1.7,-26,-2"
  [meadow_close]="-233,-797,0.6,60,-25" [forest_close]="-653,-797,0.6,-20,-25" [forest_slope_close]="-693,-797,0.7,23,-25"
  [cliff]="-13,-557,1.7,110,5" [cliff_far]="-40,-545,6,110,0"
)
names=("$@"); [ ${#names[@]} -eq 0 ] && names=("${!CAM[@]}")
for n in "${names[@]}"; do
  ../remote.sh shot "${p}_${n}.png" --scene scenes/vertical_slice.json --preset high --set tree_distance=${TREES:-3000} --size 1920x1080 --time 14 --cam "${CAM[$n]}"
done
