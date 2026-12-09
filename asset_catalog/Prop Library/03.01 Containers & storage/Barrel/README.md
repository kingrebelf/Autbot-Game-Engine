# Barrel

- Catalog entry: barrel – standing / lying
- This item: barrel standing / lying  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 10 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v2.0 rework round 2 delivered 2026-12-09; clean / worn / damaged, standing + lying, 5 colours; destroyed state not yet)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v2.0): per state (`clean`, `worn`, `damaged`): `Barrel_modern_<state>.glb` (LOD0, 51k tris, 4K PBR), `_LOD1` (20k), `_LOD2` (6k),
`_lying.glb`, `_Autbot.glb`, `_Autbot_static.glb`; shared `Barrel_modern_collision.glb`; `textures/<state>/` (4K + `2k/`) with
`variants/<red|black|olive|yellow>/` base colours; `previews/`, `source/` (.blend per state, scripts, decals, reference), `DIMENSIONS.md`, `asset.json`, `README.md`.
Round 2 added the weld seam, double-seam chimes, embossed lid rings, modelled bung fittings, a stencil and a generic label, reworked
paint, wear, rust and dents, and colour variants. The destroyed state (burst drum + debris) is next; a prototype builder is in `source/scripts/destroyed.py`.
v1.0 is kept on the server in `modern_v1_2026-12-09/`. Review images: `asset_reviews/barrel/` (`*_v2.jpg` for this round).
