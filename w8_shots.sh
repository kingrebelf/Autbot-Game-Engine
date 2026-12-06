#!/usr/bin/env bash
# Far-terrain review cameras (audit W8). Usage: ./w8_shots.sh <prefix> [names...]
p=$1; shift
declare -A CAM=(
  [a400]="34726,-13853,400,30,-18" [a1500]="34726,-13853,1500,30,-22" [a5000]="34726,-13853,5000,30,-30"
  [d5000]="34726,-13853,5000,30,-75" [near2]="34726,-13853,2,30,-12" [eyeN]="34726,-13853,2,0,0"
  [mtn]="37500,-22500,300,15,0" [eyeM]="35076,-21153,2,-21,5" [eyeM2]="33076,-22353,2,8,8" [mtn2]="34200,-19000,150,-6,2"
  [eyeE]="34726,-13853,2,90,0" [eyeS]="34726,-13853,2,180,0" [eyeW]="34726,-13853,2,270,0"
)
names=("$@"); [ ${#names[@]} -eq 0 ] && names=(a400 a1500 a5000 near2)
for n in "${names[@]}"; do
  ../remote.sh shot "${p}_${n}.png" --preset high --size 1920x1080 --time ${TIME:-12} --cam "${CAM[$n]}" ${EXTRA:-}
done
