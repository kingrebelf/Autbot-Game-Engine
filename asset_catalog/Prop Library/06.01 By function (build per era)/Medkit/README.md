# Medkit

- Catalog entry: medical: bandage, medkit, syringe, potion, stim
- This item: medkit   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 192 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern, generic, no brands, no red cross (white or green crosses only); concept by ChatGPT. Three pieces: a green moulded first-aid box (handle, two latches, hinged lid; open variant with compartments, gauze, dressings, scissors, tape and a lid strap), a soft olive nylon trauma pouch (zip with pullers, grab handle, webbing bands, cross patch; open variant with tourniquet, pressure dressing, gloves and shears), and a dark grey rugged game pickup medkit with an inset green cross, ribbed corner caps and an emissive green status light. Not animated; lids and flaps are separate nodes with hinge sockets. Clean and worn pass (worn: scuffed edges and grime in seams on the box, faded fabric and frayed webbing on the pouch, rubbed edges on the pickup). Damaged states (cracked lid corner, snapped latch and spilled contents; torn pouch with burst zip; cracked pickup shell with chips and broken light) are accepted: placeholder quality, revisit. Known weak spots: some damaged variants over the triangle budget, worn pickup bumpers subtle, tourniquet close-up dark.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
