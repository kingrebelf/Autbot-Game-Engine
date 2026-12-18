# Saw Blade

- Catalog entry: saw blade – floor track / wall [ANIM]
- This item: saw blade floor track / wall [ANIM]  (section 4.5 Traps (dungeon / puzzle / stealth))
- Priority: P2   Build wave: 3   Queue position: 169 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). No modern equivalent; built in dungeon-tomb era to match the trap set. Sandstone floor section with a long slot and a toothed iron saw blade on a hidden carriage (visible through an end grate), a crescent pendulum blade on a bronze pivot drum in a rounded voussoir arch, and a wall section whose disc blade spins out of a framed vertical slot. Clips: arm, trigger, run, reset; UCX_hazard per blade sweep. Clean and worn pass (worn: rusted blades, soft grime, grease under the slots). Damaged (cracked floor blade with missing teeth, snapped pendulum lying in a split flag, jammed wall blade in a spalled slot) is real geometry but placeholder quality, revisit: the floor-blade crack and tilt read weakly. Other weak spots: stone has less relief than the concept, grate view of the carriage is small and dark, slight wood-grain look on slot stones.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
