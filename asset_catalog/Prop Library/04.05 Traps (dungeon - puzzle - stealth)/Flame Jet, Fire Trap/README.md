# Flame Jet, Fire Trap

- Catalog entry: flame jet / fire trap [ANIM]
- This item: flame jet / fire trap [ANIM]  (section 4.5 Traps (dungeon / puzzle / stealth))
- Priority: P2   Build wave: 3   Queue position: 167 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). No modern equivalent; built in dungeon-tomb era. Sandstone wall with three bronze lion-head nozzles, floor fire-vent grate over a burner pit, bronze oil urn with wheel valve and an ember brazier. Flame jets and vent flames are optional emissive alpha nodes (hidden at rest, shown by the fire clip). Clean and worn pass (worn: soot plumes, heat tint, oil drips). Damaged (nozzle broken off, blown-out wall section, grate fallen into the pit, urn cracked with oil pool) is accepted, but the wall hole is boxy and the urn crack stair-stepped: placeholder quality, revisit. Other weak spots: worn soot reads as vertical bands, oil reads black, flames are stylised shells.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
