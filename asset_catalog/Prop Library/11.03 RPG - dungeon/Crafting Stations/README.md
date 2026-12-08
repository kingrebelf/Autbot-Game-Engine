# Crafting Stations

- Catalog entry: merchant stall, quest board, crafting stations (6.2), dungeon door with keyholes [ANIM]
- This item: crafting stations (6.2)  (section 11.3 RPG / dungeon)
- Priority: P2   Build wave: 5   Queue position: 614 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
