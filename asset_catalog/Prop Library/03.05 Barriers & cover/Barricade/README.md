# Barricade

- Catalog entry: barricade (wooden boards / concrete jersey barrier / energy shield)
- This item: barricade (wooden boards / concrete jersey barrier / energy shield)  (section 3.5 Barriers & cover)
- Priority: P2   Build wave: 3   Queue position: 111 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: in review (style modern, precast concrete jersey barrier on CC0 concrete scans: chainable 3 m segment, end cap, connection pin, debris; 3 states; v1.1, 2026-12-11)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
