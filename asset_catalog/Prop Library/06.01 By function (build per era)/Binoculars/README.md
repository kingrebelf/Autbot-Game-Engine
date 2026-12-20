# Binoculars

- Catalog entry: binoculars, spyglass, compass, map
- This item: binoculars   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 199 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern game binoculars, generic, no text or brands; concept by ChatGPT. Three pieces: olive-drab rubber-armoured roof-prism field binoculars with knurled focus wheel, twist eyecups, dioptre ring, coated objective glass over lit lens cells and a woven neck strap with pad (lens-caps variant); black porro-prism military binoculars with knurled eyepieces beside an open tan canvas case with snap tab; and compact folding binoculars with wrist lanyard and a soft neoprene zip pouch (unfolded variant). Not animated; hinge, focus wheel, eyecups, case lid and caps are separate nodes with pivots. Lens glass uses alpha BLEND (documented). Clean passes for all pieces. Worn passes for the field and compact binoculars and the case (rubbed armour edges, grime in grooves, scratched lenses, fuzzed fabric); the porro worn body reads paler and beige compared with clean because the rubbed-edge colour spreads over its broad top plates: revisit. Damaged states (shattered field objective with shards and torn armour flap, missing eyecup; porro with bent hinge and misaligned barrels, snapped case strap; compact snapped at one hinge, pouch torn) are accepted: placeholder quality, revisit. The porro dent is barely visible, the case lid hangs down the back and barely shows, and the case still looks large next to the porro.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
