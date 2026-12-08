# Golem, Automaton

- Catalog entry: golem/automaton – clockwork (rigid parts only) [ANIM]
- This item: golem/automaton clockwork (rigid parts only) [ANIM]  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P3   Build wave: 4   Queue position: 341 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
