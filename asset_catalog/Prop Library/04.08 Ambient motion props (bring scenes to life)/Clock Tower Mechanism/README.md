# Clock Tower Mechanism

- Catalog entry: clock tower mechanism [ANIM]
- This item: clock tower mechanism [ANIM]  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 185 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Generic, no maker names. Deep-green cast-iron birdcage turret clock movement on a timber stand with brass spoked going and strike trains (real teeth, 0 mm2 mesh overlap), anchor escapement, about 1.5 m pendulum, cable barrels, drop weights and leading-off rod with bevel gears (about 1.7 m tall overall); 2 m cream dial with clockwise Roman numerals, ornate hands, a ribbed cast-iron back with motion works and drive rod, on a timber wall-section base; 0.9 m bronze bell on a headstock in a timber frame with an external spring-return hammer and clapper. Clips: run (gears, escapement, pendulum ±4°), hands_turn, strike, stopped. Clean and worn pass (worn: oil halos, tarnished brass, chipped edges, yellowed dial, aged bronze with soft verdigris). Damaged states (broken teeth and sheared spoke, fallen bob and weight, cracked dial with missing wedge and bent hand, dropped cracked bell with snapped hammer) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
