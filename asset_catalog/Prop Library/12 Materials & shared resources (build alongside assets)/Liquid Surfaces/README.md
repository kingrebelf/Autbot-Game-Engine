# Liquid Surfaces

- Catalog entry (expansion 1, game-prop-catalog-expansion.md): Liquid surfaces (water, oil, blood-free paint spill, slime, lava) as decal/mesh hosts
- This item: Liquid surfaces (water, oil, blood-free paint spill, slime, lava) as decal/mesh hosts  (section 12 Materials & shared resources (build alongside assets))
- Priority: P2   Expansion wave: 3   Queue position: 1416 (expansion items #766-#2440)
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
