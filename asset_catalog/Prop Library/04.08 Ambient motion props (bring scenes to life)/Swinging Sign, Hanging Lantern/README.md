# Swinging Sign, Hanging Lantern

- Catalog entry: swinging sign / hanging lantern [ANIM]
- This item: swinging sign / hanging lantern [ANIM]  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 182 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-18). Modern-traditional, generic, no brands or text. Painted wooden tavern sign with a mug pictogram on chains from a wrought-iron scroll wall bracket; hexagonal black iron hanging lantern with glass panes and candle (plus a wall-arm set); modern flat blade sign with a key icon and light-box edge; string of five round paper lanterns on a sagging cable. Clips: idle_breeze, wind_strong, calm, flicker, light_on/off (loop-seamless; lights are emissive glow meshes animated by scale because emission animation does not export). sfx_creak sockets at the hooks. Clean and worn pass (worn: sun-faded chalky red with peeling border and corners, soot on the lantern cap, grimy glass, faded paper, scuffed blade sign). Known weak spot: the lit look is subtle in previews (flame only faintly lights the glass; paper glow mild). Damaged states (snapped chain with the sign hanging askew and split board, smashed lantern panes with shards on the ground, bent blade sign, snapped lantern cable with crumpled and burnt lanterns) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
