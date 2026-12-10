# Bed

- Catalog entry: bed – single / double / bunk
- This item: bed single / double / bunk  (section 3.3 Furniture)
- Priority: P1   Build wave: 2   Queue position: 59 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT (style modern, pine and black steel double bed matching Table/Chair, v1.1b, 2026-12-10; clean and worn BUILT, damaged placeholder quality, revisit; polish later: duvet micro-wrinkles, visible mattress sag, oval knots, faint warm slat bounce)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
