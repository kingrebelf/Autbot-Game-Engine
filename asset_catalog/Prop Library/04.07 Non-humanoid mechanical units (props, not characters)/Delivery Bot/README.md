# Delivery Bot

- Catalog entry: delivery bot (wheeled box) [ANIM]
- This item: delivery bot (wheeled box) [ANIM]  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P2   Build wave: 3   Queue position: 178 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no logos. Off-white six-wheeled sidewalk delivery robot (coral band, insulated lid with cargo bin, rocker-bogie suspension, sensor array, head/tail lights, safety flag mast); low yellow-and-grey warehouse AMR with a lift-top carrying a stackable tote, light strip, lidar slot and E-stop; tall parcel-locker robot with four icon doors, keypads and an abstract touchscreen. Clips: idle, drive, turn, curb_climb, lid_open/close, lift_up/down, door_open, stuck. Clean and worn pass (worn: yellowed shell, faded band, road grime, scuffed corners, chipped yellow, worn tyres, bent flag mast). Damaged states (sidewalk bot tipped with torn lid, lost wheel, snapped bogie, cracked sensor and spilled parcels; AMR jammed lift and cracked tote; locker bot on its back with pried doors and smashed screen) are accepted: placeholder quality, revisit. Damaged states export idle only.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
