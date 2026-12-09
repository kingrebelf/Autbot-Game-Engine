# Shovel

- Catalog entry: axe (woodcutting), pickaxe, shovel
- This item: shovel   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 6 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v1.0 built 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v1.0) is a short D-handle round-point shovel. It has a pressed steel blade with a V-rib, grooved rolled-curl treads and a riveted tubular socket.
- **Finish:** black powder coat worn to bare steel at the edge.
- **Shaft and grip:** a twill fibreglass shaft and the family's black/orange D-grip.
- **Files:**
  - `Shovel_modern.glb` (LOD0, 185k tris, 4K PBR), `_LOD1.glb` (74k), `_LOD2.glb` (22k), `_collision.glb` (3 hulls)
  - `_Autbot.glb`, `_Autbot_static.glb`
  - `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, concept)
  - `DIMENSIONS.md`, `asset.json`, `README.md`
- **Sockets:** `grip_main`, `grip_off`, `blade_tip`, `tread_l` and `tread_r`.
- **Review images:** `asset_reviews/shovel/`.
