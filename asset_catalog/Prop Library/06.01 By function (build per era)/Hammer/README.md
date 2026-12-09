# Hammer

- Catalog entry: hammer, mallet, sledge
- This item: hammer   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 1 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v2.0 rework round 2 delivered 2026-12-08, awaiting re-review)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v2.0): `Hammer_modern.glb` (LOD0, 97k tris, 4K PBR), `Hammer_modern_LOD1.glb` (41k), `Hammer_modern_LOD2.glb` (14k),
`Hammer_modern_collision.glb` (UCX), `Hammer_modern_Autbot.glb`, `Hammer_modern_Autbot_static.glb`,
`textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, reference), `DIMENSIONS.md`, `asset.json`, `README.md`.
v2 is one forged steel piece with a 4.5 mm throat fillet, a through V-slot claw, a satin finish and a crowned face; 20 oz framing hammer, 0.98 kg computed.
v1.0 is kept on the server in `modern_v1_2026-12-08/`.
Built files live on the server copy (`\MAX-AI-SERVER\AI_Assets\4TB-HDD-2\Game Asset Paks\Prop Library`); review images in `asset_reviews/hammer/` (`*_v2.jpg` for this round).
