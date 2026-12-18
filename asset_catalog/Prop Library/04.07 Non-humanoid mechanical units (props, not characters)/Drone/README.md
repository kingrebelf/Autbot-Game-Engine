# Drone

- Catalog entry: drone – quad / survey / combat [ANIM] rotors, hover bob
- This item: drone quad / survey / combat [ANIM] rotors, hover bob  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P2   Build wave: 3   Queue position: 175 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no logos. Light-grey consumer quadcopter (sleek shell, rear battery, folding arms, airfoil props, 3-axis gimbal camera); carbon-fibre survey hexacopter (1.2 m frame, 48 cm props, GPS mast, battery, underslung survey pod, skids, orange accents); matte olive armoured combat quad with four ducted fans and grilles, chin sensor turret, generic gun pod and antennas. Optional prop blur discs (alpha). Clips: idle_landed, spin_up, hover (props spin, body bobs), fly_tilt, land, scan, fire (combat). Clean and worn pass (worn: yellowed scuffed quad, faded dusty olive with edge chips and muzzle soot). Damaged crash-landed states (quad split shell with exposed PCB, snapped arm, broken props, hanging gimbal; hexa bent arms, splintered carbon, ejected battery, snapped skid; combat crushed duct, blown-off panel, cracked sensor, snapped antenna) are accepted: placeholder quality, revisit. Damaged states export idle_landed only.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
