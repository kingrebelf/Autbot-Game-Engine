# Crossbow

- Catalog entry: crossbow [ANIM]
- This item: crossbow [ANIM]  (section 8.2 Ranged – pre-gunpowder & early)
- Priority: P2   Build wave: 3   Queue position: 209 of 765
- Animated: yes, animations come later (props first)
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.0 (medieval): crossbow + bolt in clean / worn / damaged, plus a clean cocked variant. Damaged is placeholder quality, revisit. No animation clips yet.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
