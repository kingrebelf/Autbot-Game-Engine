# Training Bags

- Catalog entry (expansion 1, game-prop-catalog-expansion.md): dojo floor kit, training bags [ANIM], gladiator pit kit, wrestling ring steps
- This item: training bags [ANIM]  (section 11.17 Fighting / arena)
- Priority: P2   Expansion wave: 5   Queue position: 2287 (expansion items #766-#2440)
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
