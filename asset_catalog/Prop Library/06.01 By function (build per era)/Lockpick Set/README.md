# Lockpick Set

- Catalog entry: lockpick set, keys, keycards
- This item: lockpick set   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 196 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern game lockpick set, generic, no text or brands; concept by ChatGPT. Three pieces: a dark brown leather roll-up wallet with stitched pockets holding six picks (hook, half-diamond, snake rake, city rake, ball, extractor) and two L tension wrenches, with strap and snap (closed rolled variant); a clear acrylic practice padlock showing brass pin stacks and springs, with a thin tension wrench and hook pick in the keyway (open-shackle variant); and a folding pocket pick tool with five picks fanned out on a pivot screw (closed variant). Not animated; moving parts are separate nodes with pivots. Clear acrylic uses alpha BLEND (documented). Clean and worn pass (worn: darker softened fold and edges, rubbed pocket tops, fray tufts, dulled steel; fine scratches and edge dust on the still-clear acrylic, dulled shackle; edge wear on the folding tool plates). Damaged states (torn pocket flap with a missing, a bent and a snapped pick; cracked and chipped acrylic with bent shackle and a loose spring; folding tool with a snapped pick and dented plate) are accepted: placeholder quality, revisit. Damaged wallet LOD0 is 12.3k, slightly over the 12k budget. Low-poly CG look; group shots are wide rather than 4:3.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
