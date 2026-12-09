# Barrel - Explosive

- Catalog entry: barrel – explosive variant (with hazard marking per style)
- This item: barrel explosive variant (with hazard marking per style)  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 11 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, v1.3, approved 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built
`modern/` (v1.3): the modern barrel in signal red with original hazard markings, clean / worn / damaged, standing and lying, LODs, collision, Autbot. Review images: `asset_reviews/barrel_explosive/`.
v1.3 moved the stencil lines clear of the hazard band and replaced the bomb pictogram with an original exploding-fragments burst (review images `*_v2.jpg`). v1.2 is kept on the server in `modern_v1.2_2026-12-09/`.
Polish later: larger fragment chips in the pictogram, more space between the two stencil lines, a readable label print.
