# Mace

- Catalog entry: axe (battle), mace, hammer, club
- This item: mace   (section 8.1 Melee – by era)
- Priority: P1   Build wave: 1   Queue position: 17 of 765
- Animated: no
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style medieval, v1.2 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`medieval/` holds v1.2, a gothic flanged mace: 0.632 m, about 1.56 kg, clean / worn / damaged, LOD0 78k / 78k / 98k. It's usable as a placeholder but isn't AAA yet. I parked it after 3 rounds. v1.1 is on the server as `medieval_v1.1_2026-12-09`. Review images are in `asset_reviews/mace/` (`*_v1.2.jpg` is the latest).
Good: swept-back hooked gothic flanges with chamfer lines, pyramid-stud collars, a twisted iron wire spiral over a dark leather grip (real geometry), and a domed hammered pommel.

### Fix list for the next pass
1. Head surface: the dents read as wormy, squiggly contour lines and soft blobs. It needs crisp, medium, shallow, overlapping planishing facets with sharp edges, as on the concept (a sculpted pass or a baked high-poly facet mesh; not noise thresholds, not Voronoi).
2. Flanges: still read as a scoop. Make them more sculptural and fleur-like, matching the concept's profile and thickness.
3. Clean iron: brighter satin with strong highlights, like the concept. Ours is flat and dull.
4. Worn and damaged: give them their own dent and nick patterns (they reuse clean's). Remove the remaining cloudiness on worn.
5. Size: the package is 571 MB. Share maps between states where possible.
