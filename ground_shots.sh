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
  [cliff]="-13,-557,1.7,110,5" [cliff_far]="-40,-545,6,110,0" [cliff_face]="-20.5,-559.7,1.7,110,15" [cliff_side]="-17,-556,1.7,20,0" [far]="0,0,250,30,-12"
  [seam1]="-233,-797,1.7,0,-6" [seam2]="-233,-797,1.7,90,-6" [seam3]="-233,-797,1.7,180,-6" [seam4]="-273,-717,1.7,270,-6" [seam5]="-493,-797,1.7,64,-8" [seam6]="-73,-797,1.7,106,-8" [seam7]="-573,-777,1.7,45,-4" [cliff_wide]="-34,-565,6,100,5" [cliff2]="-628,-650,1.7,-33,10" [windthrow2]="-446,-760,1.7,-35,-14"
  [cliffA]="-42,-536,1.7,90,8" [cliffB]="-36,-552,1.7,40,8" [cliffE]="15,-535,1.7,270,0" [cliffW]="-55,-535,1.7,90,0" [cliffN]="-18,-575,1.7,180,0" [cliffS]="-18,-495,1.7,0,0" [wt1]="-455,-762,1.7,43,-15" [wt2]="-588,-861,1.7,-48,-15" [boulder_meadow]="-221.8,-795,1.7,-46,-22" [boulder_1m]="-223.6,-796.9,1.3,-49,-25" [boulder_forest]="-649.2,-835.6,1.7,-46,-25" [log2m]="-64.5,-542,1.7,-53,-25" [log_slope]="-660,-831.5,1.7,270,-20" [log_flat]="-647,-826,1.7,-48,-18" [windthrow]="-446,-763,1.7,-51,-12" [boulder_slope]="-674,-836,1.7,-52,-12"
  [meadow_2m]="-233,-797,1.7,60,-40" [meadow_sun]="-233,-797,1.7,270,-12" [cobble]="-441,-768,1.7,-20,-28" [log_r]="-62.5,-543,1.7,-40,-30"
  [moss]="-453,-768.5,1.7,-51,-28" [edge]="-330,-797,1.7,270,-6" [hill]="-233,-797,25,180,-6"
  [entity_slope]="-693,-797,1.7,23,-19"
  # steep rock faces, open ground in front (from `cargo test --release find_cliff_cameras -- --ignored --nocapture`);
  # face* are shot at noon, and every camera has a low-sun twin: add _low to its name (17.6 h)
  [face30]="-179,-1789,1.7,70,25" [face80]="-226,-1771,1.7,70,16" [faceB30]="1546,-1792,1.7,-77,25" [faceB80]="1595,-1781,1.7,-77,30" [ben150]="34726,-13853,150,60,8" [ben116]="26815,-8174,116,60,-35" [ben50]="34726,-13853,50,0,-25" [ben400]="34726,-13853,400,0,-30" [beneye]="34726,-13853,1.7,0,-3" [ap200]="-339,-1727,30,70,0" [ap100]="-245,-1763,12,70,6" [ap50]="-198,-1781,5,70,14" [ap20]="-169.8,-1791.8,2.5,70,20" [ap8]="-158.5,-1796.1,1.7,70,25"
)
names=("$@"); [ ${#names[@]} -eq 0 ] && names=("${!CAM[@]}")
for n in "${names[@]}"; do
  c=${n%_low}; t=${TIME:-14}
  case $c in face*) t=${TIME:-12};; esac
  [ "$c" != "$n" ] && t=17.6
  ../remote.sh shot "${p}_${n}.png" --scene ${SCENE:-scenes/vertical_slice.json} --preset high --set tree_distance=${TREES:-3000} --size 1920x1080 --time $t --cam "${CAM[$c]}"
done
