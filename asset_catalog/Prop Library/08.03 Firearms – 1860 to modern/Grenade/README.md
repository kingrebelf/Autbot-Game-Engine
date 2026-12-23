# Grenade

- Catalog entry: grenade, mine, explosives, C4 [ANIM]
- This item: grenade   (section 8.3 Firearms – 1860 to modern)
- Priority: P2   Build wave: 3   Queue position: 217 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.0 (modern): grenade and smoke canister, clean / worn / damaged. Damaged is placeholder quality, revisit. See modern/README.md

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
