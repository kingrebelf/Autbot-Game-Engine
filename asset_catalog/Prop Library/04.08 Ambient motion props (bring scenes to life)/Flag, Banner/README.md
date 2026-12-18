# Flag, Banner

- Catalog entry: flag / banner (cloth or baked wave) [ANIM]
- This item: flag / banner (cloth or baked wave) [ANIM]  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 180 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no real flags, logos or text. 6 m tapered aluminium flagpole with ball finial, halyard, cleat and bolted base, flying a 1.5 x 0.9 m fictional tricolour with a star emblem; pair of vertical street banners on a lamp-post bracket with tension rods; heavy fringed hall banner with tassels on an iron rod (on a wooden gantry) plus a 5 m bunting string of 10 pennants. Cloth animated with shape keys: idle_calm, wind_strong, limp (loop-seamless), raise/lower with moving halyard. Collision on poles, posts and bases only. Clean and worn pass (worn: sun-faded colours, ragged frayed fly edge with a missing corner, pole and base grime, faded banners and bunting). Damaged states (flag ripped with see-through holes and a torn hanging half, bent leaning pole, snapped halyard; street banner torn loose with a bent bracket; hall banner burnt through with charred edges; bunting rope snapped with pennants on the ground) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
