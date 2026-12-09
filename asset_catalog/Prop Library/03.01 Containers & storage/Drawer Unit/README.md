# Drawer Unit

- Catalog entry: drawer unit [ANIM] drawers
- This item: drawer unit [ANIM] drawers  (section 3.1 Containers & storage)
- Priority: P2   Build wave: 1   Queue position: 28 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, red steel tool chest v1.2, 2026-12-09; clean and worn BUILT, damaged state placeholder quality, revisit)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
