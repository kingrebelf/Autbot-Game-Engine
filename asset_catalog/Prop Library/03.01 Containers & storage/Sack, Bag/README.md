# Sack, Bag

- Catalog entry: sack / bag – full / empty / stacked
- This item: sack / bag full / empty / stacked  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 13 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, v1.2 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`modern/` holds v1.2: a woven polypropylene feed sack and a tied jute sack, each full and slumped. It's usable as a placeholder but isn't AAA yet. It was parked after 3 review rounds.
Files: per variant (`poly_full`, `poly_slumped`, `jute_full`, `jute_slumped`) LOD0 / LOD1 / LOD2 / collision / Autbot GLBs, `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend with 2K textures, scripts, concept), `DIMENSIONS.md`, `asset.json`.
Review images: `asset_reviews/sack/` (`*_v1.2.jpg` is the latest).

### Why it's parked
- **Poly sack:** reads as matte grey-white fabric at full-body distance. The concept's woven tape is bright white with strong glossy streaks per tape. The print reads mid-grey instead of solid black, and the slumped top looks like stacked flat sheets.
- **Jute sack:** the tied crown is small, busy folds. The concept has 3-4 big soft lobes above a thick multi-wrap rope tie. The body weave reads as a regular grid, and the sack is too slim and upright.

### Fix list for the next pass
1. Poly: a real tape-weave normal and height (each tape slightly domed, alternating over/under) with roughness about 0.15-0.2 on the tapes so wide shots catch streaks; albedo about 0.8; a solid black print that sits on top of the weave (ink fills the gaps).
2. Jute: a fuller, squatter body with soft bulges; a cloth-sim crown with fewer, larger lobes (coarser sim mesh, more pressure); a thick 3-4 turn rope tie with a knot and hanging ends; irregular yarn thickness and colour plus a fuzz/halo layer across the whole body.
