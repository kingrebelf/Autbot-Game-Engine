# Rotating Radar Dish

- Catalog entry: rotating radar dish [ANIM]
- This item: rotating radar dish [ANIM]  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 183 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no logos. Orange-red cut-paraboloid lattice air-surveillance radar with feed horn on struts, turntable pedestal, gear housing and drive motor on a 3 x 3 m grated platform with yellow handrails, ladder and red beacon; 4 m white geodesic radome on a cylindrical base with access door and a side-hinged service hatch showing an az/el tracking dish inside; small spinning slotted bar radar on a mast with motor box, plus a 1.8 m satcom dish on a tripod with LNB arm. Clips: sweep (seamless loop), track, idle_slow, stop, beacon_blink. Clean and worn pass (worn: faded reflector, chipped rails, grime streaks, oil stain, radome seam grime). Damaged states (torn and folded reflector with a snapped strut and scorch; shattered radome panels with debris, broken inner dish and hanging door; snapped bar antenna and knocked-over satcom) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
