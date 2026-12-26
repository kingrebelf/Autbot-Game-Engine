#!/bin/bash
# sync.sh <repo-dir> <lab-dir>: copy the planner modules of a checkout into the small lab crate (only changed files)
R=$1; L=$2; mkdir -p $L/src/architect/highways $L/rules/architect
put() { cmp -s "$1" "$2" || cp "$1" "$2"; }
for f in $R/src/architect/*.rs; do b=$(basename $f); case $b in agent.rs|lod.rs|site_tools.rs|site_traffic.rs|mod.rs|tests.rs) ;; *) put $f $L/src/architect/$b;; esac; done
mkdir -p $L/src/architect/props; for f in $R/src/architect/props/*.rs; do put $f $L/src/architect/props/$(basename $f); done
mkdir -p $L/src/architect/wheeled $L/src/vehicle/procedural; for f in $R/src/architect/wheeled/*.rs; do put $f $L/src/architect/wheeled/$(basename $f); done
for b in coach fitout look piece rims sheet standing; do put $R/src/vehicle/procedural/$b.rs $L/src/vehicle/procedural/$b.rs; done
for f in $R/src/architect/highways/*.rs; do b=$(basename $f); case $b in agent.rs|globe.rs|mod.rs|tests.rs) ;; *) put $f $L/src/architect/highways/$b;; esac; done
sed -e '/pub mod agent;/d' -e '/pub mod globe;/d' -e '/^#\[cfg(test)\]/d' -e '/^mod tests;/d' $R/src/architect/highways/mod.rs > /tmp/h.$$; put /tmp/h.$$ $L/src/architect/highways/mod.rs; rm /tmp/h.$$
sed -e '/pub mod agent;/d' -e '/pub mod lod;/d' -e '/mod site_t/d' -e '/^#\[cfg(test)\]/d' -e '/^mod tests;/d' -e 's/agent::plans_generation()/0/' $R/src/architect/mod.rs > /tmp/m.$$; put /tmp/m.$$ $L/src/architect/mod.rs; rm /tmp/m.$$
mkdir -p $L/src/architect/railways; for f in $R/src/architect/railways/*.rs; do b=$(basename $f); case $b in agent.rs|running.rs|riding.rs|mod.rs|tests.rs) ;; *) put $f $L/src/architect/railways/$b;; esac; done
sed -e '/^pub mod agent;/d' -e '/^pub mod running;/d' -e '/^pub mod riding;/d' -e '/^#\[cfg(test)\]/d' -e '/^mod tests;/d' $R/src/architect/railways/mod.rs > /tmp/w.$$; put /tmp/w.$$ $L/src/architect/railways/mod.rs; rm /tmp/w.$$
# (the pieces of broken things are the engine's business)
sed -i 's/return crate::breakables::mesh_from_data(d);/let _ = d;/' $L/src/architect/kit.rs
for f in $R/rules/architect/*.json; do put $f $L/rules/architect/$(basename $f); done
put $R/src/noise.rs $L/src/noise.rs
mkdir -p $L/assets; cp -ru $R/assets/fonts $L/assets/
mkdir -p $L/src/roadnet; for f in $R/src/roadnet/*.rs; do b=$(basename $f); case $b in tools.rs|tests.rs|mod.rs) ;; *) put $f $L/src/roadnet/$b;; esac; done
sed -e '/^pub mod tools;/d' -e '/^#\[cfg(test)\]/d' -e '/^mod tests;/d' $R/src/roadnet/mod.rs > /tmp/r.$$; put /tmp/r.$$ $L/src/roadnet/mod.rs; rm /tmp/r.$$
