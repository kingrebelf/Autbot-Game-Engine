# Wall Light

- Catalog entry: wall light (torch / sconce / bulkhead / LED strip per style)
- This item: wall light (torch / sconce / bulkhead / LED strip per style)  (section 3.4 Lighting (all with lit/unlit states + light socket))
- Priority: P1   Build wave: 2   Queue position: 60 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, v1.2, 2026-12-10; clean unlit+lit is the approved base; see PARKED_FIXLIST.md)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
