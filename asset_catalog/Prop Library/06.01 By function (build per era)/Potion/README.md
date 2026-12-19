# Potion

- Catalog entry: medical: bandage, medkit, syringe, potion, stim
- This item: potion   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 194 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern game-potion take, generic, no text or brands, no blood-red liquids (emerald health, sapphire energy, amber stamina); concept by ChatGPT. Three pieces: a corked round-bottom glass flask with glowing emerald liquid, dark red-brown wax seal with drips, twine wrap and blank paper tag; a slim glass vial bottle with sapphire liquid, screw cap and blank band, plus a wooden rack of three stoppered test tubes (blue, green, amber); and a curved leather-wrapped steel hip flask with a low domed captive cap on a hinge arm (open variant). Not animated. Glass and liquids use alpha BLEND with tinted transmission and a glow node (render-only volume depth is not in the GLBs; documented). Clean and worn pass (worn: dusty glass, darker cork, yellowed creased tag, dimmer liquids, scuffed and lightly dented flask). Damaged states (holed and cracked flask with glowing puddle, shards and cork; broken vial neck and broken test tube with spills; dented hip flask with snapped cap arm and cap on the ground) are accepted: placeholder quality, revisit. Damaged flask and vial set are over the LOD0 budget because of shards and puddles.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
