# Door

- Catalog entry: door – single [ANIM] open/close (push & pull)
- This item: door single [ANIM] open/close (push & pull)  (section 3.2 Doors, gates, entries)
- Priority: P1   Build wave: 2   Queue position: 53 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, solid-pine 4-panel shaker door, v1.2, 2026-12-10; polish later: sharper grain, ghost patches, exposure, slim hinges)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
