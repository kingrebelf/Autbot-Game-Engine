# Bandage

- Catalog entry: medical: bandage, medkit, syringe, potion, stim
- This item: bandage   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 191 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-19). Modern, generic, no brands, no red cross (a plain green cross on the tin); concept by ChatGPT. Three pieces: a white gauze roll (spiral end, loose irregular weave, about 27 cm of tail, two-tooth elastic clip), a field-dressing set (sealed and torn olive foil pouches with crimped seals and tear notch, elastic band half-rolled with absorbent pad and pressure bar), and a small hinged metal tin of individually wrapped adhesive strips with loose strips and a roll of medical tape. Not animated. Clean and worn pass (worn: dusty off-white gauze with frayed threads, duller creased pouches, chipped and dented tin, dirty tape edges). Damaged states (ragged gauze tail with a faint tan stain, punctured pouch with foil edge and spilled dressing, crushed tin with bent lid and scattered strips, squashed tape roll) are accepted: placeholder quality, revisit. Known weak spots: worn gauze slightly grey, worn tin chips soft.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
