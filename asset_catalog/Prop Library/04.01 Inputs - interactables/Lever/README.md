# Lever

- Catalog entry: lever – wall / floor / 2-state / 3-state [ANIM]
- This item: lever wall / floor / 2-state / 3-state [ANIM]  (section 4.1 Inputs / interactables)
- Priority: P1   Build wave: 2   Queue position: 76 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: in review (style modern, industrial wall-mounted power lever with cast quadrant, pull/reset/jammed clips, drivable indicator lamp; v1.1b, 2026-12-10)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
