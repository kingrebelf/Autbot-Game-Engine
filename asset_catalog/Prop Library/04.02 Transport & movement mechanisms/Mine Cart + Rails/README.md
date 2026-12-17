# Mine Cart + Rails

- Catalog entry: mine cart + rails (straight, curve, switch track [ANIM])
- This item: mine cart + rails (straight, curve, switch track [ANIM])  (section 4.2 Transport & movement mechanisms)
- Priority: P2   Build wave: 3   Queue position: 144 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.0 (modern): cart, straight 2m/1m, curve L/R, switch L/R with lever, buffer stop; damaged rails placeholder - files in modern/ (cart/ and rails/ packages)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
