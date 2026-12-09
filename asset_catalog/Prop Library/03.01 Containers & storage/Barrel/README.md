# Barrel

- Catalog entry: barrel – standing / lying
- This item: barrel standing / lying  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 10 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0 built 2026-12-08; clean / worn / damaged, standing + lying)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v1.0): per state (`clean`, `worn`, `damaged`): `Barrel_modern_<state>.glb` (LOD0, 36k tris, 4K PBR), `_LOD1` (15k), `_LOD2` (4.4k),
`_lying.glb`, `_Autbot.glb`, `_Autbot_static.glb`; shared `Barrel_modern_collision.glb`; `textures/<state>/` (4K + `2k/`), `previews/`,
`source/` (.blend per state, scripts, reference), `DIMENSIONS.md`, `asset.json`, `README.md`. 200 L / 55 gal tight-head drum, 0.88 m tall.
Built files live on the server copy (`\MAX-AI-SERVER\AI_Assets\4TB-HDD-2\Game Asset Paks\Prop Library`); review images in `asset_reviews/barrel/`.
