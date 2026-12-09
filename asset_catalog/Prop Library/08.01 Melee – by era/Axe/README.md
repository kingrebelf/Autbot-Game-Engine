# Axe

- Catalog entry: axe (battle), mace, hammer, club
- This item: axe (battle)  (section 8.1 Melee – by era)
- Priority: P1   Build wave: 1   Queue position: 16 of 765
- Animated: no
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style medieval, v1.2 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`medieval/` holds v1.2: a bearded one-handed battle axe (0.63 m, about 1.44 kg) in clean, worn and damaged states. It's usable as a placeholder but isn't AAA yet. It was parked after 3 rounds; v1.1 and v1.0 are kept in the build folder's `_old/`.
Files per state: LOD0 / LOD1 / LOD2 / Autbot / Autbot_static GLBs; shared `Axe_medieval_collision.glb`, `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, concept), `DIMENSIONS.md`, `asset.json`.
Review images: `asset_reviews/axe/` (`*_v1.2.jpg` is the latest).

### Why it's parked
A readable game axe, but not the concept: the head steel reads as blue-black plastic with a cell-like dent pattern, the edge bevel looks pasted on, the head is boxy at the eye, the haft grain is plain, the wrap is a flat dark band, and the damaged crack wanders.

### Fix list for the next pass
1. Head steel: warm grey aged iron, not blue (base sRGB about 0.30-0.36 grey with a slight brown cast), roughness 0.45-0.6 with variation, fine pitting, darker scale in the dent hollows and brighter worn ridges. Irregular, mixed-size dents (layered noise or a sculpted pass), not a uniform cell tessellation.
2. Edge bevel: blend it in with grind scratches that cross the boundary; narrower near the beard, as in the concept.
3. Head shape: deeper, more curved beard and a narrower eye; less boxy at the eye and poll.
4. Haft: scanned wood from `Prop Library/_shared/materials/wood` (or a scanned oak set once downloads are allowed) instead of procedural grain; a flared knob at the butt and an oiled, darker hand-wear zone.
5. Wrap: reddish-brown leather with a thin lacing cord spiralling over it.
6. Damaged: the crack should follow the grain (long, fairly straight, splintered), not wander.
