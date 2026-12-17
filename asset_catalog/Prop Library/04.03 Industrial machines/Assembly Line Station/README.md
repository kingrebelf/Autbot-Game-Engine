# Assembly Line Station

- Catalog entry: assembly line station [ANIM]
- This item: assembly line station [ANIM]  (section 4.3 Industrial machines)
- Priority: P2   Build wave: 3   Queue position: 157 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). Modern aluminium-extrusion assembly workstation (bins, balancer, monitor arm, andon, drawer unit) and belt conveyor with pallet/stop gate; clean, worn and damaged pass. Weak spots: worktop cut marks are raised slivers, mat wear reads as a soft oval, belt does not scroll (rollers spin).

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
