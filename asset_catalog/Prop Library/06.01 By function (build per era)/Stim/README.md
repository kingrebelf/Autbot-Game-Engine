# Stim

- Catalog entry: medical: bandage, medkit, syringe, potion, stim
- This item: stim   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 195 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern/near-future game stim, generic, no text or brands; concept by ChatGPT. Three pieces: a graphite pen auto-injector with glowing teal cartridge window, knurled grip ring, needle shroud and clip end cap (closed at rest, open pose in node extras; used variant); a press-to-skin puck with saturated yellow reservoir under a clear dome, dark rubber foot with pull tab and a status ring (lit variant); and a fabric bandolier strip holding teal, yellow and violet cartridges plus a loose cartridge. Not animated. Glass and liquids use alpha BLEND (documented); preview puddles use a render-only translucent look, GLB keeps the flat liquid material. Clean and worn pass (worn: edge wear on shroud, grip ring and cap, hazed scratched pen window, edge wear on the puck band, fine dome scratches, soft fabric fray tufts). Damaged states (split pen body with shattered window and teal puddle, cracked puck dome with yellow spill, torn bandolier loop with broken cartridge and spill) are accepted: placeholder quality, revisit. A small dark gap remains behind the plunger in the damaged pen split at oblique angles; damaged pen is slightly over 8k LOD0.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
