# Spyglass

- Catalog entry: binoculars, spyglass, compass, map
- This item: spyglass   (section 6.1 By function (build per era))
- Priority: P2   Build wave: 3   Queue position: 200 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-20). Modern-era game spyglasses, generic, no text or brands; concept by ChatGPT. Three pieces: a collapsible brass three-draw spyglass with stitched dark leather barrel wrap, polished joint rings, sliding eyepiece sunshade and a fitted objective cap on a chain (collapsed variant); a black rubber-armoured tactical monocular with tan grip inlays, knurled focus ring, twist eyecup, webbing flank strap and hinged flip cover; and an olive spotting scope with 45-degree eyepiece, focus knob and sunshade on a three-leg tabletop tripod with ball head. Not animated; draw tubes, cover, cap and tripod legs are separate nodes with pivots or slide axes. Lens glass uses alpha BLEND over lit lens cells (documented). Clean and worn pass (worn: brass patina in joints and polished ring edges, scuffed leather with fray, rubbed monocular and scope armour edges and ridges with recess dust, scratched lenses). Damaged states (dented brass barrel with bent draw tube, cracked objective with shards, torn leather; monocular with snapped cover and torn eyecup; spotting scope tipped over with a bent tripod leg and cracked sunshade) are accepted: placeholder quality, revisit. The monocular flip cover rests open on top of the barrel and reads as a shallow hoop; the worn tripod legs read bright silver; the brass dent is modest.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
