# Crushing Piston Floor

- Catalog entry (expansion 1, game-prop-catalog-expansion.md): crushing piston floor [ANIM]
- This item: crushing piston floor [ANIM]  (section 3.9 Hazards)
- Priority: P3   Expansion wave: 4   Queue position: 1568 (expansion items #766-#2440)
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
