# Shovel

- Catalog entry: axe (woodcutting), pickaxe, shovel
- This item: shovel   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 6 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v3.0 built 2026-12-09, review round 3)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
`modern/` (v3.0) is a short D-handle round-point shovel. It has a dished pressed steel blade, with the socket flowing into a crisp V-rib under a formed shoulder. The ribbed curl treads are formed from the blade's top edge, and the D-grip is one two-shot moulded piece. Earlier versions are kept in `modern_v1.0_2026-12-09/` and `modern_v2.0_2026-12-09/`.
- **Finish:** black powder coat worn to bare steel at the edge.
- **Shaft and grip:** a twill fibreglass shaft and the family's black/orange D-grip.
- **Files:**
  - `Shovel_modern.glb` (LOD0, 286k tris, 4K PBR), `_LOD1.glb` (115k), `_LOD2.glb` (34k), `_collision.glb` (3 hulls)
  - `_Autbot.glb`, `_Autbot_static.glb`
  - `textures/` (4K + `2k/`), `previews/` (incl. `concept_comparison.jpg`), `source/` (.blend, scripts, concept)
  - `DIMENSIONS.md`, `asset.json`, `README.md`
- **Sockets:** `grip_main`, `grip_off`, `blade_tip`, `tread_l` and `tread_r`.
- **Review images:** `asset_reviews/shovel/` (`*_v3.jpg` is the latest).

## Polish later (not blocking)
- **D-grip yoke:** where the arms meet the Y-yoke, the edge between orange and black is slightly ragged.
- **Rib and tread curl:** next to the socket, a faint dark crease shows where the rib meets the tread curl. It is visible only in extreme close-up.
