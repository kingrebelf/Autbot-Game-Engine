# Wall Cover

- Catalog entry: wall cover – low / high (chest-high for shooters)
- This item: wall cover low / high (chest-high for shooters)  (section 3.5 Barriers & cover)
- Priority: P1   Build wave: 2   Queue position: 64 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: in review (style modern, precast concrete cover kit: jersey barrier, T-wall, low wall, end cap; v1.1, 2026-12-10)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
