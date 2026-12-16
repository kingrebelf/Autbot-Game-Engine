# Conveyor Belt

- Catalog entry: conveyor belt – straight / curve / ramp [ANIM] scrolling
- This item: conveyor belt straight / curve / ramp [ANIM] scrolling  (section 4.2 Transport & movement mechanisms)
- Priority: P2   Build wave: 3   Queue position: 142 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.0 (modern): straight 2m, curve 90, incline, drive end, idler end, legs 850/1250; damaged placeholder - files in modern/

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
