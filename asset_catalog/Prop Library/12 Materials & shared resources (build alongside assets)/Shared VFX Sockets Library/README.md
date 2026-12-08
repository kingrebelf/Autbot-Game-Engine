# Shared VFX Sockets Library

- Catalog entry: Shared VFX sockets library (smoke, sparks, fire, steam, muzzle flash, magic glow) – props only define sockets
- This item: Shared VFX sockets library (smoke, sparks, fire, steam, muzzle flash, magic glow) – props only define sockets  (section 12 Materials & shared resources (build alongside assets))
- Priority: P2   Build wave: 3   Queue position: 246 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
