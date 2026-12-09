# Light Source Handheld

- Catalog entry: light source handheld (torch, lantern, flashlight)
- This item: light source handheld (torch, lantern, flashlight)  (section 6.1 By function (build per era))
- Priority: P2   Build wave: 1   Queue position: 46 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: PARKED (style modern, v1.2, 2026-12-09; clean is the base, worn/damaged rework later)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.


# Flashlight (modern) PARKED at v1.2 (2026-12-09): fix list for the revisit
Keep: clean unlit and lit (retraced head, 8-scallop bezel, 6 fins, LED die, soft beam pool). They are the base.
1) Worn (the reason for parking): procedural scratch masks keep failing.
   - First make a worn concept image from the clean hero render (image-to-image: worn only at the edges; anodising rubbed through on the crenellation tips, fin crests, hex corners, tail-cap edge and clip line).
   - Camera-project it onto the model, the way the planter and wardrobe were done.
   - Target: thin edge rub (about 0.3 mm on crests, not wide bright bands), no lines across flats or the bezel faces, and the grip slightly satin-polished.
2) Worn reflector close-up: crisp and polished; use a cleaner environment so it doesn't look blotchy or painterly.
3) Damaged: real localised corrosion blooms (white aluminium oxide with pitting) at the seams, threads and dents. Keep the two dents, the cracked lens and the bent clip. Currently a placeholder.
4) Bezel scallops: slightly sharper, like the concept.
5) Lit vs unlit heroes use different cameras (the lit one is frontal to show the LED die); match framing size if possible.
