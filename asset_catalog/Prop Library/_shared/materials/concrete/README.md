# Shared concrete materials (Prop Library/_shared/materials/concrete)

Scanned PBR concrete sets for every concrete prop in the library (barriers, plinths, bases, walls, kerbs, bunkers...).
Start a concrete material from one of these at true real-world scale instead of a purely procedural surface, then add the prop's own staining, spalls, chips, scuffs and decals on top. Use the concept only for tone; never upsample the concept as a texture.

All sets are from **Poly Haven** (https://polyhaven.com) and are released under **CC0 1.0 (public domain)**:
https://polyhaven.com/license. No attribution is required; the authors are credited here anyway.
Downloaded 2026-12-11, 4K JPG, with Ben's approval.

Each folder has `<id>_diff_4k.jpg` (albedo, sRGB), `<id>_rough_4k.jpg` (roughness, linear), `<id>_nor_gl_4k.jpg` (normal, OpenGL / +Y, linear), `<id>_disp_4k.jpg` (height, linear), `<id>_ao_4k.jpg` (ambient occlusion, linear) and `LICENSE.txt`.

| Folder | What it is | Real size of the 4K square | Source | Authors |
|---|---|---|---|---|
| `concrete_wall_008` | Smooth light grey cast/form concrete with faint form-panel lines and small bug holes. Base for precast barriers, plinths and clean walls. | 2.71 m | https://polyhaven.com/a/concrete_wall_008 | Dario Barresi, Charlotte Baglioni |
| `concrete_wall_007` | Weathered beige-grey form concrete with horizontal lift lines and stains. Worn barriers, retaining walls, older plinths. | 2.16 m | https://polyhaven.com/a/concrete_wall_007 | Dario Barresi, Rico Cilliers, Charlotte Baglioni |
| `granular_concrete` | Rough granular concrete with exposed fine aggregate. Fracture faces, spalls, broken chunks, rough-cast surfaces. | 2.40 m | https://polyhaven.com/a/granular_concrete | Dario Barresi, Michael Jenkins |
| `concrete` | Board-formed architectural concrete with vertical form-board strips and bug holes. Walls, bunkers, brutalist pieces. | 4.00 m | https://polyhaven.com/a/concrete | Rob Tuytel |

## Use
- Sample at true scale: 4096 px per the real size above (e.g. concrete_wall_008: 4096 px / 2.71 m, about 1.5 px/mm).
- Break up tiling on long pieces with random offsets and flips per face or per segment.
- Fracture/spall faces: use `granular_concrete` for the broken aggregate.
