# Robot Arm on Rail, Ceiling Gantry

- Catalog entry: robot arm on rail / ceiling gantry [ANIM]
- This item: robot arm on rail / ceiling gantry [ANIM]  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P2   Build wave: 3   Queue position: 176 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-18). Modern, generic, no logos. Safety-orange 6-axis industrial robot (cast shoulder, ribbed upper arm, counterbalance, finned motors, conduit, two-finger gripper) on a 4 m floor linear rail with cable chain; aluminium T-slot XYZ ceiling gantry (~3.5 x 2.3 x 2.7 m) with boxed Z slide and 4-cup vacuum plate; safety cell kit: yellow mesh fence panels with interlocked door, light-curtain pair, teach pendant with E-stop, green/amber/red stack light. Clips: idle, pick_place (robot and gantry, loopable), estop (halts, stack light red), door_open, reset. UCX collision plus hazard volumes. Clean and worn pass (worn: faded chalky orange with edge chips, grease seams and drips, dust; scuffed fence bottoms). Damaged states (slumped robot with snapped gripper, open J2 cover, torn conduit, bent rail; gantry dropped bridge, bent Z column, buckled post, torn cups; flattened fence panel, hanging door, smashed pendant, broken stack light) are accepted: placeholder quality, revisit. Damaged states export a small idle clip only.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
