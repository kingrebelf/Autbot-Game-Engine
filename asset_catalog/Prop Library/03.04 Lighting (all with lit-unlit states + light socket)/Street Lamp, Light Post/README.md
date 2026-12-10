# Street Lamp, Light Post

- Catalog entry: street lamp / light post
- This item: street lamp / light post   (section 3.4 Lighting (all with lit/unlit states + light socket))
- Priority: P2   Build wave: 3   Queue position: 107 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: in review (style modern, 6 m tapered galvanised pole on concrete plinth with LED luminaire; unlit + lit, head_only/pole_only; v1.1, 2026-12-10)

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
