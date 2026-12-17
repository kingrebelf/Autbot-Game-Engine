# Cannon

- Catalog entry: cannon – field / ship / fortress [ANIM] recoil
- This item: cannon field / ship / fortress [ANIM] recoil  (section 4.4 Defensive / weapon emplacements (no operator))
- Priority: P2   Build wave: 3   Queue position: 159 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). Black-powder era (~1750-1860), as a modern cannon would duplicate #161 Artillery; field cannon on spoked carriage and garrison cannon on truck carriage behind a stone rampart with embrasure. Clean, worn and damaged pass. Weak spots: worn rust stains subtle at hero distance, breeching rope a plain tube that detaches from the wall during fire_recoil, damaged field slump subtle.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
