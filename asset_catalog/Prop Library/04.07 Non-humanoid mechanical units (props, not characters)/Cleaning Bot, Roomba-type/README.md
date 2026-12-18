# Cleaning Bot, Roomba-type

- Catalog entry: cleaning bot / roomba-type [ANIM]
- This item: cleaning bot / roomba-type [ANIM]  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P2   Build wave: 3   Queue position: 177 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no logos. Round charcoal robot vacuum (gloss lid, lidar turret, bumper, ring light, side and main brushes, dustbin) with auto-empty dock; light-grey commercial floor-scrubber robot (teal stripe, sensor band, light bar, tanks, disc brush deck, squeegee, touchscreen, E-stop); square window-cleaning bot with twin pads and tether; blue-grey pool crawler with tracks, roller brushes and handle. Clips: idle, drive, turn, bump, dock, scrub, climb, stuck. Clean and worn pass (worn: scratched lid, hair on brushes, dust in seams, yellowed scrubber with skirt grime and water stains, chlorine-faded pool bot with algae in track grooves). Damaged states (flipped vacuum with cracked lid, hanging bumper and spilled bin; scrubber tipped on its side with lid off, shattered light bar, torn squeegee; window bot pad off and tangled tether; pool bot track off, snapped roller, cracked shell) are accepted: placeholder quality, revisit. Damaged states export idle only.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
