# Map

- Catalog entry: binoculars, spyglass, compass, map
- This item: map   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 202 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-20). Modern-era game maps, generic, no text, letters, numbers or brands; map art drawn in code (contours, river, lake, forest, roads, symbols, red route with a circled X); concept by ChatGPT. Three pieces: an accordion-folded paper topographic map partly unfolded with a rising curled panel and a plain cover with a coloured band (closed packet variant); a clear PVC waterproof map case with white seal bar, grommets, a map sheet inside and a black neck cord lying on the ground; and a rolled paper map tied with brown cord beside an olive map tube with its cap off (capped variant). Not animated; cap and panels are separate nodes. PVC uses alpha BLEND (documented). Clean and worn pass (worn: crease grime, dog-eared corners, coffee rings and pencil lines on the map, scuffed PVC and seal, rubbed tube rims and contact line, fuzzed cord). Damaged states (map torn along a fold with the panel beside it and a scorch hole; case split with the sheet sliding out and the cord snapped; tube split and dented with the cap lost) are accepted: placeholder quality, revisit. Known weak spots: the scorch hole shows dark floor; the PVC reads slightly grey over the dark floor; the torn fold edge is slightly stepped.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
