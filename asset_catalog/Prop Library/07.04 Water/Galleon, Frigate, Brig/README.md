# Galleon, Frigate, Brig

- Catalog entry: galleon / frigate / brig (masts, sails [ANIM], cannons)
- This item: galleon / frigate / brig (masts, sails [ANIM], cannons)  (section 7.4 Water)
- Priority: P2   Build wave: 4   Queue position: 294 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
