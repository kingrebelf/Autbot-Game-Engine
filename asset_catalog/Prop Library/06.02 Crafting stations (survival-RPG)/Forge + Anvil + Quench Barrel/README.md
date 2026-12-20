# Forge + Anvil + Quench Barrel

- Catalog entry: forge + anvil + quench barrel
- This item: forge + anvil + quench barrel   (section 6.2 Crafting stations (survival/RPG))
- Priority: P2   Build wave: 3   Queue position: 204 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-20). Modern survival crafting station built from scrap, generic, no text or brands; concept by ChatGPT; deliberately different from the #153 industrial forge. Three pieces: a car brake-drum charcoal forge set into a welded square-tube steel table with sheet top, back shield, lower shelf, air pipe and hand-crank blower, irregular charcoal lumps with glowing gaps (low emission) and tongs and poker on the table (unlit variant with cold ashy coals); an anvil made from a horizontal section of railroad rail with a ground flat face and tapered horn end, welded to a plate on a heavy pipe stand with gussets and base plate, with a cross-peen hammer and bar stock; and a cut-down 55-gallon steel drum quench barrel with rolled rim, rebar handles, dark water with scale flakes and a hooked rod. Not animated; blower crank is a separate node with pivot. Water uses alpha BLEND (documented). Sockets fire_socket, work_surface and quench_socket. Clean and worn pass (worn: heat tint and soot, rust on edges and stands, polished rail face and hammer face, ash and scale on the floor, rusted barrel rim and water line). Damaged states (bent table leg and tilt, cracked drum with spilled coals, snapped crank, cracked rail horn with chunk, bent base plate, split barrel with puddle and lower water) are accepted: placeholder quality, revisit. Known weak spots: the puddle edge is hard and flat; floor debris chips are polygonal; stand and frame textures are soft at about 7 px/cm.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
