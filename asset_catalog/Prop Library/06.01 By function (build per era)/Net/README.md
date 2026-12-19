# Net

- Catalog entry: fishing rod, net, trap
- This item: net   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 186 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-18). Modern, generic, no brands. Telescoping-handle landing net (about 1.4 m) with oval hoop, yoke and a dark-green diamond-mesh bag; monofilament cast net (about 2.3 m) as a gathered hand-loaded pile with horn, coiled hand line and lead-weighted lead line, plus a spread-flat variant with brail lines; 3 x 2 m green knotted commercial net draped over a timber sawhorse with an orange/white float line and a heavy lead line, folds piling on the ground. Mesh is alpha-masked (glTF alphaMode MASK, double-sided); ropes are real geometry. Not animated. Clean and worn pass (worn: sun-bleached mesh, caught seaweed ribbons, oxidised lead, scuffed floats, worn grip). Damaged states (torn alpha holes with frayed strands, bent hoop and snapped handle, tangled cast net with missing lead arc, big drape rip with missing/cracked floats and a snapped hanging float line) are accepted: placeholder quality, revisit. Known weak spots: landing bag reads sock-like, seaweed is plain ribbons.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
