# Splitter, Merger

- Catalog entry: conveyor network (4.2), splitter/merger [ANIM], inserter arm [ANIM], smelter [ANIM], assembler [ANIM]
- This item: splitter/merger [ANIM]  (section 11.21 Factory / automation)
- Priority: P2   Build wave: 5   Queue position: 740 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
