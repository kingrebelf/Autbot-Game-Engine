# Cabinet, Wardrobe

- Catalog entry: cabinet / wardrobe [ANIM] doors
- This item: cabinet / wardrobe [ANIM] doors  (section 3.1 Containers & storage)
- Priority: P2   Build wave: 1   Queue position: 27 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, oak wardrobe v1.3, 2026-12-09; clean and worn BUILT, damaged state placeholder quality, revisit)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
