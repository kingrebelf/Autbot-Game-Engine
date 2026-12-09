# Chisel

- Catalog entry: saw, chisel, wrench, screwdriver, pliers
- This item: chisel   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 1   Queue position: 35 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, 25 mm bevel-edge chisel v1.0b, 2026-12-09; clean and worn BUILT, damaged placeholder quality, revisit: rust blooms with pitting, geometry crack)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
