# Weather Vane, Wind Chime

- Catalog entry: weather vane / wind chime [ANIM]
- This item: weather vane / wind chime [ANIM]  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 181 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-18). Modern-traditional, generic, no logos. Copper rooster weather vane (sickle-feather tail, comb, cut-outs) on an arrow over N/E/S/W compass arms, globe balls and a roof saddle mount; six-tube aluminium wind chime with wooden top disc, striker and wind sail; painted double-wheel garden whirligig on a stake; small three-cup anemometer with tail vane. Clips: idle_breeze, wind_strong, calm (loop-seamless; vane hunts and swings, chime tubes swing on their cords without intersecting, wheels and cups spin). sfx_chime socket at the striker. Clean and worn pass (worn: green verdigris copper, weathered grey wood, oxidised tubes with water spots, frayed cords, faded spinner with edge chips). Damaged states (bent arrow, snapped compass arm, twisted mount; chime with snapped cords, fallen tubes and cracked disc; spinner with broken blades and a leaning stake; anemometer with a lost cup and bent mast) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
