# Dagger

- Catalog entry: sword (short / long / great), dagger
- This item: dagger   (section 8.1 Melee – by era)
- Priority: P1   Build wave: 1   Queue position: 15 of 765
- Animated: no
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style medieval, v1.1 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`medieval/` holds v1.1: a rondel dagger (0.362 m, about 0.39 kg) in clean, worn and damaged states. Usable as a placeholder, not AAA yet. Parked after 3 rounds; v1.0 is on the server as `medieval_v1.0_2026-12-09`.
The silhouette, proportions and blade facets are good. Review images are in `asset_reviews/dagger/` (`*_v1.1.jpg`).

### Fix list for the next pass
1. Guard disc: a fine, dense, small-scale peened texture (or a nearly flat satin face) at roughness 0.35-0.45, with a slightly worn, darker rim as in the concept. No big blotchy Voronoi cell dents, no near-chrome.
2. Pommel disc: the same satin aged steel as the guard, not wet chrome or plastic. Make the button a faceted pyramid or octagonal peen, not a smooth dome.
3. Grip: black textured leather over clearly raised cord bands with a brown thread line. Darker, with crisp leather grain and a stitch line.
4. Damaged blade: keep it straight. Corrosion, pitting and a chipped or snapped tip, not a bend or droop.
5. Weight: LOD0 under about 80k tris, with the detail baked to normals (v1.1 is 231-325k, 407 MB).
