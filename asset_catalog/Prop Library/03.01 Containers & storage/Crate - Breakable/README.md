# Crate - Breakable

- Catalog entry: crate – breakable variant + debris
- This item: crate breakable variant + debris  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 9 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built
`modern/` (v1.0): the medium crate pre-fractured into 89 pieces: intact `Crate_breakable_modern.glb` (22.6k tris) plus `Crate_breakable_modern_fractured.glb` (one node and hull per fragment) and a debris manifest JSON with masses. Review images: `asset_reviews/crate_breakable/`.
