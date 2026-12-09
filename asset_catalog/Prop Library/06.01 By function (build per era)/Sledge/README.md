# Sledge

- Catalog entry: hammer, mallet, sledge
- This item: sledge   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 3 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, v3.0 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`modern/` holds v3.0. It's usable as a placeholder but isn't AAA yet. It was parked after 3 review rounds; v2.0 and v1.0 are kept in dated folders.
Files: `Sledge_modern.glb` (LOD0, 75k tris, 4K PBR), `_LOD1.glb` (32k), `_LOD2.glb` (11k), `_collision.glb` (2 hulls), `_Autbot.glb`,
`_Autbot_static.glb`, `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, concept), `DIMENSIONS.md`, `asset.json`.
Review images: `asset_reviews/sledge/` (`*_v3.jpg` is the latest).

### Why it's parked
- **Scale:** a 10 lb head (4.75 kg) on a 0.32 m club handle isn't a real tool.
- **Forging:** it still reads soft and blurry in close-up next to the concept.

### Fix list for the next pass
1. Scale the v3 head uniformly to a 4 lb (~2 kg) head: about ×0.75, ~122 mm long and ~51 mm across flats. Keep the v3 ratios (2.4 : 1, faces 0.9 × across-flats, very short neck).
2. Make the hammer facets and grain crisper and sharper-edged, with a higher-res or tiling detail normal map.
3. Make the steel slightly lighter and greyer, to match the concept's raw forged look.
