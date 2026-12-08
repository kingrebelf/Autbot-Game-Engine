# Resource Nodes

- Catalog entry: resource nodes – ore vein, tree stump, crystal cluster, scrap pile (depletion states)
- This item: resource nodes ore vein, tree stump, crystal cluster, scrap pile (depletion states)  (section 9 Pickups, loot & world-UI props)
- Priority: P3   Build wave: 4   Queue position: 365 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
