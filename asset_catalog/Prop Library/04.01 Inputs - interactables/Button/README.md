# Button

- Catalog entry: button – wall / floor / big red / pressure plate [ANIM]
- This item: button wall / floor / big red / pressure plate [ANIM]  (section 4.1 Inputs / interactables)
- Priority: P1   Build wave: 2   Queue position: 77 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern v1.1b, 2026-12-10: signal-yellow cast-alloy wall push-button station, green lit mushroom START with deep hood, red STOP, legend plates, cable gland; clean, worn and damaged built)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
