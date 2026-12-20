# Compass

- Catalog entry: binoculars, spyglass, compass, map
- This item: compass   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 201 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-20). Modern-era game navigation compasses, generic, no text, letters, numbers or brands; concept by ChatGPT. Three pieces: an olive-drab military lensatic compass with rounded body, hinged cover lid with round sight window and wire, folding rear sight with magnifier, thumb loop, floating dial with luminous dots under a crystal and knurled bezel (closed variant); a clear acrylic baseplate orienteering compass with edge ruler ticks, direction-of-travel arrow, magnifier inset, liquid-filled capsule with orange and white needle, ribbed bezel and orange cord lanyard; and a round brass hinged pocket compass with crown stem, ring bail, cream dial and blued needle under glass (closed variant). Not animated; lids, sight, bezels and needles are separate nodes with pivots. Glass, acrylic and liquid use alpha BLEND (documented). Clean and worn pass (worn: gunmetal edge wear on the lensatic edges, hinge and thumb loop, scratched crystal and capsule, brass patina in recesses with polished edges and an aged dial). Damaged states (cracked lensatic crystal with shards, bent lid and snapped sight wire; baseplate snapped across with the piece beside it and a cracked capsule; brass lid torn off at the hinge with shattered glass and a bent needle) are accepted: placeholder quality, revisit. Known weak spots: the worn and damaged lensatic body reads slightly darker olive than clean (revisit); the lanyard is a faceted loop; the acrylic reads grey-tinted over the dark floor.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
