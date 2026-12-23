# Fabricator, 3D Printer

- Catalog entry: fabricator / 3D printer (sci-fi) [ANIM]
- This item: fabricator / 3D printer (sci-fi) [ANIM]  (section 6.2 Crafting stations (survival/RPG))
- Priority: P2   Build wave: 3   Queue position: 208 of 765
- Animated: yes, animations come later (props first)
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.2 (2026-12-23). Modern survival-base fabrication set, generic, no text, numbers or brands; concept by ChatGPT (the build is cleaner and less rusty than the concept, by design). Three pieces: an open-frame desktop FDM 3D printer (black extrusion frame, heated bed with a half-printed orange part, X gantry and print head, orange filament spool feeding the extruder, control box with an abstract bar-and-graph screen); an enclosed fabricator cabinet (off-white steel with dark panels, hinged door with a smoky window showing the inner gantry and bed, side control panel with screen and buttons, two material cartridges, vents, feet and power cable); and a fabricator workbench (steel bench with pegboard and hanging tools, parts tray with printed brackets and gears, filament spools, scrap bin and power strip). [ANIM] item: bed, gantry, print head, spool, door, inner gantry and buttons are separate nodes with pivots; clips come later. Sockets include output_tray and power_in. Clean and worn pass (worn: thin edge wear strips, light dust on top faces, a stringy failed print, taped cable, amber-tinted scratched window). Damaged states (printer with two kinked uprights, tilted top frame, dropped gantry and fallen spool; cabinet with cracked window, door ajar, loose cartridge and scorched vents; bench with a torn pegboard corner resting on the top and spilled tools) are accepted: placeholder quality, revisit. Known weak spots (revisit): worn window amber is too saturated and its scratches glow; the clean window is dark smoky; the torn pegboard piece has clean edges; close-ups are soft (about 6 px/cm). The screen and window glow are low-strength emission and stay in the GLBs.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
