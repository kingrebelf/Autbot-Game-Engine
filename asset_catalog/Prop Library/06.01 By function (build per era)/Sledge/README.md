# Sledge

- Catalog entry: hammer, mallet, sledge
- This item: sledge   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 3 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0 built 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v1.0): `Sledge_modern.glb` (LOD0, 63k tris, 4K PBR), `_LOD1.glb` (26k), `_LOD2.glb` (9k), `_collision.glb` (2 hulls),
`_Autbot.glb`, `_Autbot_static.glb`, `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, concept),
`DIMENSIONS.md`, `asset.json`, `README.md`. It shares the modern hammer's grip and the mallet's fibreglass handle (one hand-tool family).
Review images: `asset_reviews/sledge/`.
