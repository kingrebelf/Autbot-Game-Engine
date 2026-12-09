# Shared wood materials (Prop Library/_shared/materials/wood)

Scanned PBR wood sets for every wood prop in the library (crates, chests, barrels, shelves, pallets, tool handles, bows...).
Start a wood material from one of these instead of a purely procedural grain, then add the prop's own wear, dirt, knots and decals on top.

All sets are from **Poly Haven** (https://polyhaven.com) and are released under **CC0 1.0 (public domain)**:
https://polyhaven.com/license. No attribution is required; the authors are credited here anyway.
Downloaded 2026-12-09, 4K JPG, with Ben's approval.

Each folder has `<id>_diff_4k.jpg` (albedo, sRGB), `<id>_rough_4k.jpg` (roughness, linear), `<id>_nor_gl_4k.jpg` (normal, OpenGL / +Y, linear) and `<id>_disp_4k.jpg` (height, linear).

| Folder | What it is | Real size of the 4K square | Source | Authors |
|---|---|---|---|---|
| `raw_plank_wall` | Raw, unfinished pale pine/spruce planks, knots, saw marks, some blue-stain and pink patches. Best general pine for crates, pallets, shelves. | 1.87 m | https://polyhaven.com/a/raw_plank_wall | Dimitrios Savva |
| `rough_pine_door` | Dark stained rough-sawn pine boards with a cross rail. Good for medieval chests, doors, darker furniture. | 2.0 m | https://polyhaven.com/a/rough_pine_door | Dimitrios Savva |
| `plank_flooring_03` | Grey-brown weathered raw planks with gaps between them. Outdoor wood, old crates, docks. | 2.25 m | https://polyhaven.com/a/plank_flooring_03 | Jenelle van Heerden, Matterfield |
| `weathered_planks` | Dark brown, very weathered vertical planks with nail holes and dents. Barns, old barrels, damaged states. | 2.0 m | https://polyhaven.com/a/weathered_planks | Dario Barresi, Dimitrios Savva |
| `plywood` | Clean birch-type plywood face veneer. Modern shelving, cases, sheet goods. | 0.5 m | https://polyhaven.com/a/plywood | Rob Tuytel |

## How the crate uses it (pattern for other props)
`crate_modern/source/build.py` finds the seam-free board segments in `raw_plank_wall` (row and butt-joint detection, saved as `scan_segs.json`), and gives every board its own per-vertex `suv` coordinates into one segment long enough for that board, at true scale (4096 px / 1.87 m), with a random start offset and random flips, so no two boards match. `texture.py` samples the scan's albedo (contrast +0.3, per-board tint and slight desaturation), roughness and height (as bump), then layers the prop's own knots, dirt, edge wear, nail stains and stencils on top before baking.
