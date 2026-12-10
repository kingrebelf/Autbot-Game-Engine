# Crowbar, Pry Bar

- Catalog entry: crowbar / pry bar
- This item: crowbar / pry bar   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 1   Queue position: 39 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, 600 mm hex wrecking bar, v1.2, 2026-12-10; clean and worn; damaged is placeholder quality, revisit)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.


# Crowbar (modern) PARKED at v1.1 (2026-12-09): fix list. Quick scripted revisit, first in line when we come back.
Keep: the V-claw (4 mm rounded root, 18 mm at the tips, tines tapered in thickness), the deep crimson gloss with orange peel, and the clean flats.
1) Gooseneck: the v1.1 swell overshot. It reads as a broad flat crescent or ladle, much wider than the stock. In the concept, the bend stays roughly stock-thick in plan (1.2x at most), with a gentle forged swell in depth only, and the hook is compact. Go back toward v1.0b's width with a slight swell.
2) Worn: the chips run as long, wide grey streaks along every hex edge. Use smaller, discrete chips concentrated at the bend, the claw root and the pry end (the hoe recipe: hoe_modern/source/tex.py and mat.py).
3) Ground steel: darker, less flat white.
4) Lettering: readable at hero distance, as real geometry emboss (not normal only).
5) Damaged: a placeholder (not reworked in round 3).


## Polish later
- Slightly duller claw steel.
- Legible "600 mm" marking.
- Worn chips a little less round/dotted (more irregular).
- Damaged state: placeholder quality, revisit.
