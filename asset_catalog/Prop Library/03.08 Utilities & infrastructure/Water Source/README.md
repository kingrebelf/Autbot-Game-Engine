# Water Source

- Catalog entry: water source – well / pump / tap / fountain [ANIM]
- This item: water source well / pump / tap / fountain [ANIM]  (section 3.8 Utilities & infrastructure)
- Priority: P2   Build wave: 3   Queue position: 128 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: - Status: BUILT v1.2 (modern). Damaged state is placeholder quality. Tap and hydrant are over their tri budgets; fountain bowl exterior reads a little dark; GLBs embed 1k LOD0 textures (4k atlases in 4k/). Package on Max: Prop Library/03.08 Utilities & infrastructure/Water Source/modern/

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
