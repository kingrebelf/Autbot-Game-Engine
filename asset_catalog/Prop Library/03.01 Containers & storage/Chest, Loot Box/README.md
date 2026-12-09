# Chest, Loot Box

- Catalog entry: chest / loot box – closed / open [ANIM] lid
- This item: chest / loot box closed / open [ANIM] lid  (section 3.1 Containers & storage)
- Priority: P1   Build wave: 1   Queue position: 12 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, v1.4, approved 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

Modern build: steel job-site tool chest, closed and open GLBs, LOD0 81.8k tris. On the server in `modern/`. Review images in `asset_reviews/chest/`.
v1.4: in the open state the padlock is off the staple and stands beside the chest; `Padlock` is its own node in every GLB except Autbot_static. The smear around the side handle is replaced by clean paint wear. v1.3 is kept on the server in `modern_v1.3_2026-12-09/`.
Polish later: lower the body to the concept's 1.7:1 proportions, heavier wear on the lid lip, harder cast edges on the brackets.
