# Blinking Server Rack, Control Panel

- Catalog entry: blinking server rack / control panel (emissive anim)
- This item: blinking server rack / control panel (emissive anim)  (section 4.8 Ambient motion props (bring scenes to life))
- Priority: P2   Build wave: 3   Queue position: 184 of 765
- Animated: no
- First style to build: modern (then medieval / modern / scifi_hard as needed)
- States to consider: clean, worn, damaged, destroyed (debris), open/closed, on/off, lit/unlit - whichever apply
- Status: BUILT v1.1 (2026-12-18). Modern, generic, no logos or readable text. 42U black server rack (0.6 x 1.1 x 2.0 m) with perforated hinged door, servers with many blue/green/amber status LEDs, a 48-port switch with port LEDs, colour patch-cable bundles sagging into side managers, PDU and UPS; a 1.8 m sloped control console with 3 abstract-dashboard monitors, illuminated mimic buttons and toggles, 3 analog gauges, joystick, keyboard and e-stop; a grey wall-mounted control cabinet with window door, DIN-rail breakers, pilot lights, selector, meter and HMI touchscreen. Clips: idle_blink, alarm, power_off, door_open (scale-keyed emissive glow meshes). Clean and worn pass (worn: dust, edge chips, messy cables, worn keyboard, dirty window). Damaged states (rack on its side with torn door, pulled servers and burnt PDU; smashed and fallen monitors; door hanging off, burnt breakers, cracked HMI) are accepted: placeholder quality, revisit.

## Folder layout when built
`<style>/` per style tag, e.g. `modern/`, each with: `<id>.glb` (full PBR), `<id>_LOD1.glb`, `<id>_LOD2.glb`,
`<id>_Autbot.glb` (dense vertex colour), `textures/`, `previews/`, `source/` (.blend + scripts), `DIMENSIONS.md`, `asset.json`.
