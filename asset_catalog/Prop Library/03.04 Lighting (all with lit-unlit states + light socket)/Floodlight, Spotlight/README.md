# Floodlight, Spotlight

- Catalog entry: floodlight / spotlight [ANIM] pan/tilt
- This item: floodlight / spotlight [ANIM] pan/tilt  (section 3.4 Lighting (all with lit/unlit states + light socket))
- Priority: P2   Build wave: 3   Queue position: 110 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, die-cast LED floodlight on slim U-yoke, unlit + lit, v1.2b, 2026-12-10; all states BUILT)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
