# Hammer

- Catalog entry: hammer, mallet, sledge
- This item: hammer   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 1 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v3.0 rework round 3 delivered 2026-12-09, awaiting re-review)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v3.0): `Hammer_modern.glb` (LOD0, 97k tris, 4K PBR), `Hammer_modern_LOD1.glb` (41k), `Hammer_modern_LOD2.glb` (14k),
`Hammer_modern_collision.glb` (UCX), `Hammer_modern_Autbot.glb`, `Hammer_modern_Autbot_static.glb`,
`textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, reference), `DIMENSIONS.md`, `asset.json`, `README.md`.
Round 3 shaped the grip (palm swell, waist, flared angled butt, S-contour overmould), deepened the shank front-to-back and made the head 8% larger.
Earlier versions are kept on the server in `modern_v1_2026-12-08/` and `modern_v2_2026-12-09/`.
Built files live on the server copy (`\MAX-AI-SERVER\AI_Assets\4TB-HDD-2\Game Asset Paks\Prop Library`); review images in `asset_reviews/hammer/` (`*_v3.jpg` for this round).
