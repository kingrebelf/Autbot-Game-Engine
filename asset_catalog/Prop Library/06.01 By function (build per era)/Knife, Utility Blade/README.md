# Knife, Utility Blade

- Catalog entry: knife / utility blade
- This item: knife / utility blade   (section 6.1 By function (build per era))
- Priority: P1   Build wave: 1   Queue position: 7 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: IN REVIEW (style modern, v3.0, review round 3, 2026-12-09)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.

## Built (in review)
- `modern/` (v3.0; v2.0 and v1.0 kept in `modern_v2.0_2026-12-09/` and `modern_v1.0_2026-12-09/`) is a heavy-duty retractable utility knife. It has a two-shot body (orange frame, black pebble-dot inserts), a die-cast nose and spine, a ribbed slider, a notched trapezoid blade with a ground bevel, and Torx screws.
- **Files:** `Knife_modern.glb` (LOD0, 139k tris, 4K PBR), `_LOD1.glb` (56k), `_LOD2.glb` (17k), `_collision.glb` (3 hulls) and `_Autbot.glb` (vertex colours). Sockets: grip_main, thumb, blade_tip, lanyard.
- **Review images:** `asset_reviews/utility_knife/` (round 2 images end in `_v2`, round 3 in `_v3`).
