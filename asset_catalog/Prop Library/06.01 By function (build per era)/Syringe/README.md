# Syringe

- Catalog entry: medical: bandage, medkit, syringe, potion, stim
- This item: syringe   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 193 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern, generic, clinical, no brands or text, no red cross; concept by ChatGPT. Three pieces: a 10 ml clear disposable syringe (graduation ticks without numbers, rubber stopper, separate plunger node on the barrel axis, green needle hub, steel needle, separate cap, pale amber liquid), an emergency auto-injector pen (blue safety cap, orange tip, ribbed grip, liquid window, hidden fired-tip variant node), and a small glass vial with stopper and aluminium crimp seal, a 1 ml syringe and a sealed blister pack on a satin stainless kidney dish. Not animated. Transparent glass and plastic use alpha BLEND (documented); everything else is opaque. Clean and worn pass (worn: scuffed cloudy barrel, grimy plunger press, rubbed injector edges, water-spotted dish, dusty vial). Damaged states (cracked syringe barrel with leaked puddle and chipped flange, bent needle, injector split open with cracked window and missing cap, broken vial with shards and a puddle in the dish, torn blister) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
