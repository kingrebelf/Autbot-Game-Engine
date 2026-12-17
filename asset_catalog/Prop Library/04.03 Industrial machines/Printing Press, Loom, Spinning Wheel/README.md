# Printing Press, Loom, Spinning Wheel

- Catalog entry: printing press / loom / spinning wheel [ANIM]
- This item: printing press / loom / spinning wheel [ANIM]  (section 4.3 Industrial machines)
- Priority: P2   Build wave: 3   Queue position: 154 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-17). Traditional craft-workshop era (no modern equivalent); clean + worn pass, damaged state placeholder quality, revisit (no press frame chip, loom beater break mostly hidden at hero angle).

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
