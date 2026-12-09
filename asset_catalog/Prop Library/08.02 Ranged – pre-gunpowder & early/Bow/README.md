# Bow

- Catalog entry: bow (short/long/recurve) [ANIM] draw + arrows + quiver
- This item: bow (short/long/recurve) [ANIM] draw + arrows + quiver  (section 8.2 Ranged – pre-gunpowder & early)
- Priority: P1   Build wave: 1   Queue position: 24 of 765
- Animated: yes, animations come later (props first)
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style medieval, yew longbow v1.1 placeholder, 2026-12-09; fix list in package README)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
