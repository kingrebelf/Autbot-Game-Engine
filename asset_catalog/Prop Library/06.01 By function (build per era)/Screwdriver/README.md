# Screwdriver

- Catalog entry: saw, chisel, wrench, screwdriver, pliers
- This item: screwdriver   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 1   Queue position: 37 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, PH2 screwdriver v1.2 placeholder, 2026-12-09; see modern/PARKED_FIXLIST.md)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
