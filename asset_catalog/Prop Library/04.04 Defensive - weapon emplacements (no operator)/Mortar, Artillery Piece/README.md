# Mortar, Artillery Piece

- Catalog entry: mortar / artillery piece [ANIM]
- This item: mortar / artillery piece [ANIM]  (section 4.4 Defensive / weapon emplacements (no operator))
- Priority: P2   Build wave: 3   Queue position: 161 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). Generic modern mortar pit (3-course sandbag ring, crates, bombs) and towed field howitzer; clean, worn and damaged pass. Split rule: the howitzer breech block, lever and elevation arc read crude after round 2, so that fine mechanism is PARKED for the gun pipeline while the piece is BUILT. Weak spots: small-part textures soft, worn mud modest at hero distance, damaged mortar hero is a high view, damaged mortar breech_open clip absent (lid smashed).

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
