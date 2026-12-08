# Trees

- Catalog entry: trees – 3–5 species per biome, + dead/burnt variants
- This item: trees 3–5 species per biome, + dead/burnt variants  (section 5.3 Nature (non-creature, non-character))
- Priority: P1   Build wave: 4   Queue position: 254 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
