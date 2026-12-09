# Hammer

- Catalog entry: hammer, mallet, sledge
- This item: hammer   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 1 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0 built 2026-12-08; rework round 2 in progress)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/`: `Hammer_modern.glb` (LOD0, 37k tris, 4K PBR), `Hammer_modern_LOD1.glb`, `Hammer_modern_LOD2.glb`,
`Hammer_modern_collision.glb` (UCX, 3 hulls), `Hammer_modern_Autbot.glb`, `Hammer_modern_Autbot_static.glb`,
`textures/` (4K + `2k/`), `previews/`, `source/` (.blend, scripts, reference), `DIMENSIONS.md`, `asset.json`, `README.md`.
Built files live on the server copy (`\MAX-AI-SERVER\AI_AssetsTB-HDD-2\Game Asset Paks\Prop Library`); review images in `asset_reviews/hammer/`.
