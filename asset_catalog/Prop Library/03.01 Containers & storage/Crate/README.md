# Crate

- Catalog entry: crate – small / medium / large
- This item: crate small / medium / large  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 8 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built
`modern/` (v1.0): small, medium and large (`Crate_<size>_modern*.glb`: LOD0 15-26k tris, LOD1, LOD2, collision, Autbot), 4K + 2K textures per size, previews, source. Review images: `asset_reviews/crate/`.
