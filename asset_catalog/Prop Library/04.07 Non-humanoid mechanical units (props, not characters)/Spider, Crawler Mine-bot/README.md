# Spider, Crawler Mine-bot

- Catalog entry: spider/crawler mine-bot (multi-leg, simple IK) [ANIM]
- This item: spider/crawler mine-bot (multi-leg, simple IK) [ANIM]  (section 4.7 Non-humanoid mechanical units (props, not characters))
- Priority: P2   Build wave: 3   Queue position: 179 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Near-future military-industrial, generic, no logos. Gunmetal six-legged spider mine-bot (hazard-orange accents, charge dome, recessed sensor-eye cluster, 3-segment legs); olive-drab four-legged heavy crawler mine with hydraulic pistons, clawed feet, tilting sensor head and top canister with hazard band; three tiny eight-legged scuttlers with a cylindrical deployment pod. Armatures with baked IK. Clips: idle (eye pulse), walk (tripod and diagonal gaits), turn, burrow, pop_up, arm (eye red, status blink, dome rise), lunge, pod_open. UCX collision plus trigger spheres. Clean and worn pass (worn: mud-caked feet, damp lower legs, dust, faded paint and hazard band, edge chips, oily joints). Damaged states (spider with two legs blown off, leg on the floor, cracked dome and shattered eye; heavy collapsed with snapped piston, hanging head, crushed canister, bent panel; pod lid ripped off with crushed scuttlers) are accepted: placeholder quality, revisit. Damaged states export idle only.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
