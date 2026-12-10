# Security Camera

- Catalog entry: security camera [ANIM] sweep, detect
- This item: security camera [ANIM] sweep, detect  (section 4.6 Security & surveillance)
- Priority: P1   Build wave: 2   Queue position: 85 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: in review (style modern, bullet CCTV camera on knuckle wall bracket, pan/tilt nodes with patrol/track/disabled clips; v1.1b, 2026-12-10)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
