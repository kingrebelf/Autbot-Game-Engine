# Ammo, Weapon Crates

- Catalog entry: cover set (all heights), destructible cover, ammo/weapon crates, killhouse targets [ANIM] pop-up
- This item: ammo/weapon crates   (section 11.1 Shooter)
- Priority: P2   Build wave: 5   Queue position: 597 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: QUEUED

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
