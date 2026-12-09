# Club

- Catalog entry: axe (battle), mace, hammer, club
- This item: club   (section 8.1 Melee – by era)
- Priority: P1   Build wave: 1   Queue position: 19 of 765
- Animated: no
- First style to build: medieval (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style medieval, v1.1 kept as a placeholder, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Parked
`medieval/` holds v1.1: an iron-banded war club, 0.80 m and about 1.4 kg, in clean, worn and damaged states. LOD0 is 74k / 74k / 79k triangles. It is usable as a placeholder but isn't AAA yet. It was parked after 2 rounds because the gap to the concept is still large. Review images are in `asset_reviews/club/` (`*_v1.1.jpg`).

### Fix list for the next pass
1. Head: a heavy bulbous head clearly wider than the haft (about 2.5x at its widest), with crisp adze and knife cuts: flat planes with sharp ridges. The current facets read as soft, blobby planes with 3 mm rounded edges.
2. Wood: dark, rough, weathered oiled oak in a deep red-brown, matching the concept. The current wood reads smooth and orange. Use a scanned set with more contrast (or a scanned oak set once downloads are allowed), raise the grain, and darken the recesses. Remove the remaining faint rectangular patch on the haft.
3. Iron bands and studs: use the war hammer recipe properly. The bands are flat mid-grey; they need dark scale, bright broken chamfer lines and a hot strip light. On the damaged state, avoid rounded grey rust patches on the flat band faces.
4. Thong: a soft leather loop that drapes and sags onto the table (a cloth sim or a hand-shaped curve). The current one is a stiff, leaf-shaped ring.
5. States: dents on the worn state should read at hero distance. Fix the comb-like striped band at the edge of the damaged grip tear.
