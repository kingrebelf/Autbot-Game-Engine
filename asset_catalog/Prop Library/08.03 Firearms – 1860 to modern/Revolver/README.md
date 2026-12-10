# Revolver

- Catalog entry: revolver, pistol
- This item: revolver   (section 8.3 Firearms – 1860 to modern)
- Priority: P1   Build wave: 1   Queue position: 20 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (modern gun-forge rebuild, 2026-12-10; guide, clips, sights and material kept; see PARKED_FIXLIST.md)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
