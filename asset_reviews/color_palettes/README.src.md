# Color Palette Files for Lowpoly, Toon, Toy

- Catalog item 245, section 12 Materials & shared resources
- Status: BUILT v1.0 (lowpoly, toon, toy)

15 ready palettes: three styles with five themes each. Every palette has **the same 32 color rows and 8 brightness steps in the
same cells**, so a model painted once can switch season, mood or even style by swapping one small texture.

| Style | Themes (first one is the default) | Look |
|---|---|---|
| `lowpoly/` | summer, autumn, winter, desert, night | natural, slightly muted; matte |
| `toon/` | day, sunset, moonlit, candy, spooky | vivid, strongly color-shifted shadows, tinted ink lines |
| `toy/` | bright_plastic, wooden_blocks, modelling_clay, pastel_nursery, retro_tin | clean product colors; each theme has its own gloss |

Look at `<style>/previews/overview_<style>.jpg` first, then `card_<style>_<theme>.png` for every color with its name and hex value.

## What is in each style folder

- `textures/palette_<style>_<theme>.png`: the palette sheet, 256 x 256 (16 px cells). This is the base color texture.
- `textures/..._gradient.png`: same layout, rows blended smoothly, for soft vertical fades. Same colors at the cell centres.
- `textures/palette_<style>_orm.png` (toy: one per theme): occlusion, roughness, metalness. `palette_<style>_emissive.png`: the glow row.
- `textures/toon_light_ramp_*.png` (toon only): shading ramps for cel shaders; x = N dot L from 0 to 1, multiply over the base color.
- `swatches/`: the same colors as `.ase` (Adobe), `.aco` (Photoshop), `.gpl` (Krita, GIMP, Inkscape, Aseprite), `.hex` and `.json`
  (hex, linear RGB, UV, roughness, metalness by name).
- `blend/Palettes_<style>.blend`: one material per theme, marked as assets, plus the demo scene.
- `demo/diorama_<style>_<theme>.glb`: the demo scene, one mesh and one material.

## Layout

Rows, top to bottom. Left half: grass, leaf, pine, moss, dirt, sand, rock_warm, rock_cool, water, snow, wood_light, wood_mid,
wood_dark, plaster, brick, concrete. Right half: red, orange, yellow, lime, green, teal, sky, blue, purple, pink, leather, grey,
steel, gold, copper, glow.

Steps, left to right: 0 ink (outlines), 1 deep, 2 shade, 3 dim, **4 base**, 5 light, 6 bright, 7 pale. Start with step 4, use 3 and 5
for variation, 2 for shadow and 7 for edges. The glow row is eight separate lights: red, orange, yellow, green, cyan, blue, violet, white.

## Painting a model

Scale each face's UVs down to a **single point in the middle of a cell**. Then colors never bleed, whatever the filtering or distance.
UV of a cell (glTF, v down): `((column + 0.5) / 16, (row + 0.5) / 16)`; right-half rows start at column 8.

In Blender (5.1 or newer) `tools/blender_palette.py` does it by name: `paint(obj, "wood_mid_4_base", faces)`,
`reskin(obj, "lowpoly", "winter")`, `add_outline(obj, "toon", "day")`. Set View Transform to Standard, or Blender's film curve
changes the colors. The toon material's light direction is `LIGHT` in that file, not the scene's lamps; its shadow only sees the
object itself (untick Only Local on the Raycast node for shadows from other objects).

## In Autbot (tested with the engine build of 23 December 2026)

- The GLBs load as they are, and swapping themes works. No color bleeding seen, also from 60 m away.
- Tinting an entity: its `color` takes **linear** RGB. Use the `linear` values from the swatch `.json`; hex or rgb values come out pale.
- Colors look more saturated in the engine's daylight than in the Blender previews (grass and red roofs most).
- The engine's own `toon` picture style adds ink lines but also boosts saturation, so the toon palettes turn neon in it.
  Use the default style for them, or a lowpoly palette (same layout) with the toon style: tested with summer, colors are
  still boosted (the roof turns bright orange) but not neon.
- The glow row stays visible at night but is weak, washes out towards white and lights nothing around it. Add a light with
  `spawn_light`, or use a separate glow piece as described in the Emissive, Glow Material Presets item.

## Limits

- Snow and plaster are close to each other in several themes, on purpose; do not rely on that pair to tell things apart.
- Night and moonlit are darkened palettes for a painted night look. Under real night lighting use the day palette instead.
- Red against green and similar pairs were not checked for color-blind players.
- Winter ground reads as light grey in Autbot, not bright white; use the snow row, steps 5 to 7, where it must be white.
- Not tested in Unity, Unreal or Godot. Swatch files were checked by reading them back, not by opening them in Adobe or other apps.

## Rebuild or add a theme

Edit the hex values in `tools/palette_data.py`, then run `build_palettes.py`, `demo_scene.py <style>`, `make_blend.py`,
`make_cards.py` and `check_palettes.py`. Everything here is self-made; nothing was downloaded. Preview text uses Inter (SIL OFL).
