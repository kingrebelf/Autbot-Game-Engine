# Checkpoint, Save Point

- Catalog entry: checkpoint / save point (bonfire, flag, terminal, statue) [ANIM]
- This item: checkpoint / save point (bonfire, flag, terminal, statue) [ANIM]  (section 9 Pickups, loot & world-UI props)
- Priority: P2   Build wave: 3   Queue position: 237 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
