#!/bin/bash
# lab: the generator on its own, with a small software renderer
set -e
cd "$(dirname "$0")"
mkdir -p /mnt/raid0/autbot-people/hairlab; cp -r Cargo.toml src sync.sh /mnt/raid0/autbot-people/hairlab/; cd /mnt/raid0/autbot-people/hairlab
S=${1:-/mnt/raid0/autbot-people/hair}
mkdir -p src/charstudio assets
rm -rf src/charstudio/human; cp -r $S/src/charstudio/human src/charstudio/human
rm src/charstudio/human/clips*.rs; sed -i '/pub mod clips;/d' src/charstudio/human/mod.rs
[ -e assets/human ] || ln -s $S/assets/human assets/human
nice ~/.cargo/bin/cargo build --release 2>&1 | grep -E "^(error|warning: unused)|-->|^ +\||Finished|rror" | head -60
