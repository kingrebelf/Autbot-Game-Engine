# Hoe

- Catalog entry: farming: hoe, rake, scythe, sickle, pitchfork, watering can
- This item: hoe   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 1   Queue position: 41 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, v1.2, 2026-12-09; head rebuild later)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.


# Hoe (modern) PARKED at v1.2 (2026-12-09): fix list for the revisit
Keep (good recipes, reuse them):
- **Worn chips and rust-from-chips: the best in the library so far.** Crisp paint chips held to the blade edges, with rust blooming out of the chips on damaged. Other builders should reuse it (see `source/` in this package).
- Tapered ash shaft (40 to 31 mm, 51 mm knob), warm lacquered wood, polished hand zones and grime on worn.
- Powder coat with orange peel.
Fix (the reasons for parking):
1) Neck and blade head: rebuild through part-forge or image-to-3D once Moon-Pie is back. The script-built head reads as a squarish plate on a short stub hook ("paddle on a stick"). The concept has a tall swan neck that lifts a wide trapezoid blade well away from the ferrule.
2) Ground bevel: a thin bright ground edge (about 10-12 mm wide on the face, a crisp paint line), not a thick white slab down one side.
3) Shaft: still reads thin at hero distance; check against the concept in the render.
4) Damaged split: turn it toward the hero camera, or widen it so it reads at hero distance.
5) Hero camera matched to the concept (no camera fit has been done yet).
