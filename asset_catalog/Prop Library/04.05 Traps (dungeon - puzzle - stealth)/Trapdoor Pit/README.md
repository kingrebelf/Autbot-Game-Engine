# Trapdoor Pit

- Catalog entry: trapdoor pit [ANIM]
- This item: trapdoor pit [ANIM]  (section 4.5 Traps (dungeon / puzzle / stealth))
- Priority: P2   Build wave: 3   Queue position: 170 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). No modern equivalent; built in dungeon-tomb era to match the trap set. Sandstone floor with two stone-faced trapdoor leaves on iron frames and hinge knuckles, latch bar and pressure flag; a 2.5 m stackable pit shaft (ground socket at the rim) with iron spike bed and forged U-rungs; a flush disguised pit with a sagging sand-dusted reed mat and loose flags. Clips: arm, trigger (leaves drop, latch slides, plate depresses; mat collapses), reset. Clean and worn pass (worn: seam dirt, rust, damp lower shaft, mineral staining). Damaged (torn-off leaf, cracked leaf, broken edge flags, snapped and bent spikes, collapsed shaft wall, torn mat) is accepted but placeholder quality, revisit: torn leaf hangs oddly, mat edge simple, rubble chunky-simple. Damaged trapdoor rest min z is below 0 by design (leaf hangs into the pit). Shaft previews are cutaways.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
