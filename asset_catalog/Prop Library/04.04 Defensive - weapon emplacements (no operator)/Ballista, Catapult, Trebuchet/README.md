# Ballista, Catapult, Trebuchet

- Catalog entry: ballista / catapult / trebuchet [ANIM]
- This item: ballista / catapult / trebuchet [ANIM]  (section 4.4 Defensive / weapon emplacements (no operator))
- Priority: P2   Build wave: 3   Queue position: 160 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). Medieval siege engines (~1100-1400): torsion ballista, mangonel catapult, counterweight trebuchet; clean, worn and damaged pass. Weak spots: rust run-off and timber checks subtle at hero distance, trebuchet arm reads close to the frame from the hero angle, damaged states have no clips, 4k worn/damaged normal+ORM are 2k files (size cap).

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
