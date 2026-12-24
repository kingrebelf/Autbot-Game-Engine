# Maps

The engine draws maps of everything it simulates: a town or a forest, a whole planet, the star system and the
galaxy, and the floor plans of buildings. Every map comes in ten built-in styles, from a phone-app map to an old
parchment scroll, and any style can be reskinned field by field. Maps are drawn on the CPU from the same
procedural data the renderer uses, so they always match the world. There is also an in-game minimap.

| | | |
|---|---|---|
| ![modern](images/maps/town_modern.jpg) | ![scroll](images/maps/town_scroll.jpg) | ![dark](images/maps/town_dark.jpg) |
| `modern`: a town with a walking route from a bedroom to the inn, and a drive along the roads | `scroll`: the same town on parchment | `dark` |
| ![topo](images/maps/region_topo.jpg) | ![satellite](images/maps/region_satellite.jpg) | ![sketch](images/maps/town_sketch.jpg) |
| `topo`: a 4 km region with contours and a hike | `satellite`: the real ground colours | `sketch` |
| ![globe](images/maps/world_satellite_globe.jpg) | ![flat](images/maps/world_scroll_flat.jpg) | ![pixel](images/maps/town_pixel.jpg) |
| a world map as a globe | the whole planet, flat, on a scroll | `pixel` |
| ![system](images/maps/system_hologram.jpg) | ![galaxy](images/maps/galaxy_hologram.jpg) | ![interior](images/maps/interior_blueprint.jpg) |
| the star system (`hologram`) | the galaxy | a floor plan (`blueprint`) |

## One call

    make_map {}                                                         # 1 km around the player, modern style
    make_map {style: "scroll", size: 4000, title: "The Goosewick Hills"}
    make_map {kind: "world", style: "satellite"}                        # a globe centred on the player
    make_map {kind: "world", projection: "flat", style: "scroll", width: 1600, height: 800}
    make_map {kind: "system", style: "hologram"}
    make_map {kind: "galaxy", style: "hologram"}
    make_map {kind: "interior", building: "inn", floor: 1, style: "blueprint"}

The console has the same: `map`, `map world satellite`, `map system hologram`, `map area scroll 3000`.

Every map returns `georef`, which says how pixels map to the world (centre, metres per pixel, rotation or
projection), so an agent can place things on the map or read positions off it.

## Kinds

| kind | what | main parameters |
|---|---|---|
| `area` | a town, a forest, a region: anything from 10 m to 2,000 km across | `center` (any target) or `x`/`z`, `size` (metres across), `heading` (rotate so that heading is up) |
| `world` | a whole planet | `projection`: `globe` (one lit hemisphere, with stars) or `flat` (equirectangular), `lat`/`lon` to centre on, `graticule` |
| `system` | the star system seen from above, with orbits, moons and year lengths | `scale`: `log` (default; everything fits) or `linear` |
| `galaxy` | the galaxy face on, with the systems in it and "you are here" | `radius_ly`, `arms`, `seed` |
| `interior` | a floor plan: rooms, walls, doors, stairs | `building`, `floor` |

Area maps draw the terrain (height colours or the real ground colours), water, forest, hillshade, contours,
roads, buildings (as floor plans when zoomed in closer than `plans_below_mpp`), place and road names, NPCs and the
player. World maps show the places navigation knows about.

## Overlays

- World maps show the cities, roads and ferries of [`plan_world`](HIGHWAYS.md#a-whole-planet) (`cities: false` hides them).
- `markers: [{pos: [x, z], label, icon, color, size}]` (on world maps `lat`/`lon` instead of `pos`). Icons: `pin`,
  `dot`, `star`, `flag`, `x`, `house`, `castle`, `skull`, `tree`, `ring`, or the path of a `.png` of your own.
- `routes: [{to, from?, profile?, color?, label?}]` are planned with [navigation](NAVIGATION.md) and drawn; the
  reply has each route's length and time. Or draw your own line with `routes: [{points: [[x, z], ...]}]`.
- `player: false` and `npcs: false` hide those; `npc_names: true` labels NPCs; `labels: false` hides names.

## Styles

`map_styles` lists them with every field. The built-ins:

| style | look |
|---|---|
| `modern` | clean phone-app map: soft land, white roads with casings, pins, a blue route |
| `dark` | night-mode app map |
| `satellite` | the ground as seen from above, natural colours, hillshade |
| `topo` | topographic: height colours, contour lines, a kilometre grid, scale bar |
| `scroll` | old parchment: sepia ink, hand-drawn coasts with ripples, little trees and mountains, compass rose, ornate border, a dashed red route ending in an X |
| `blueprint` | white lines on blue, for floor plans and technical maps |
| `hologram` | sci-fi display: cyan on black, glow and scan lines; good for space maps |
| `pixel` | retro pixel art with few colours |
| `minimal` | flat and quiet, pale |
| `sketch` | pencil on white paper |
| `minimap` | the in-game minimap's default: mid-tone land by height, dark forests, blue water, clear roads, buildings coloured by use |

### Reskinning

Pass an object instead of a name: a `preset` plus any fields to change. Colours are `"#rrggbb"`, a name such as
`gold`, or `[r, g, b]`.

    make_map {style: {preset: "scroll", route: "#1d4fa0", forest_symbols: "dots", border: "double"}}
    make_map {style: {preset: "modern", land_mode: "natural", road: "#ffe08a", route: "#ff2d55"}}
    make_map {style: {preset: "scroll", paper_texture: "art/my_paper.png"}, markers: [{pos: [120, -40], icon: "art/dragon.png", label: "Here be dragons"}]}

Main fields: `land_mode` (`natural`, `ramp`, `flat`) and `land` (colours from low to high), `water_shallow`,
`water_deep`, `coast`, `coast_ripples`, `forest`, `forest_symbols` (`fill`, `dots`, `trees`, `none`), `hillshade`,
`contour_interval`, `mountain_symbols`, `road`, `road_casing`, `road_width`, `path`, `building`, `room`, `wall`,
`door`, `ink`, `halo`, `label_scale`, `title_scale`, `grid`, `compass` (`none`, `arrow`, `rose`), `scale_bar`,
`border` (`none`, `line`, `double`, `ornate`), `route`, `route_width`, `route_dash`, `marker`, `player`, `npc`,
`space`, `stars`, `orbit`, `glow`, `paper`, `paper_color`, `paper_texture`, `vignette`, `wobble`, `sepia`,
`quantize`, `pixelate`, `scanlines`, `round`, `kind_colors` (colour buildings by use). Unknown fields are refused with the list of valid ones.

## The minimap

The minimap sits in the bottom-right corner while playing (`M` toggles it). It follows the player,
shows the ground by height with hillshade, forests, water, roads and buildings, NPCs, and an arrow for which way you
face. It can be north-up or heading-up, round or square.

Markers of the game UI ([GAME_UI.md](GAME_UI.md#kinds)), and so the goals of missions and activities, show as coloured
discs, on the rim when they are off the map. A marker with `route: true` also gets the way there as a line: planned on a
worker thread on foot or by road for the car, and again when the player strays more than 35 m or the goal moves. The
minimap follows the player's `hud_scale`.

It names what is around you, most important first, and leaves out any label that would overlap another:
districts and other areas (places whose kind is `district`, `zone`, `neighbourhood`, `quarter`, `suburb`, `town`,
`park` and so on, in capitals), then hospitals, police, fire stations, schools and town halls, then shops, inns,
temples and stations, then other places, workshops and farms, and houses once you zoom in below 180 m. A building is
called by its `name`, or else by its `kind` ("Hospital", "Train Station"). Buildings are coloured by use, and the
same colour marks their label: medical red, civic blue, worship violet, transit teal, commerce amber, industry brown.
Settlement generators get all of this by passing `name` and `kind` to `nav_add`, and districts as places.

    set_minimap {style: "scroll", radius_m: 500, rotate: true, corner: "top-left", round: false, labels: false}

Console: `minimap`, `minimap in`, `minimap out`, `minimap zoom 800`, `minimap rotate`, `minimap round`,
`minimap style dark`. The map image is drawn on a worker thread when the player has moved a little or turned (about
0.15 s for the default 288 x 288 on a 4-core machine; `cells` sets it, 16 to 384), uploaded as one small texture, and drawn smoothed with an anti-aliased
round frame by the HUD shader. The image reaches a quarter further than the minimap shows; between redraws the shader
slides and turns it under the player, who stays fixed in the middle, so the map scrolls smoothly at any speed. To preview it without a game window:
`AUTBOT_MAP_PREVIEW=out cargo test --release preview_minimap -- --ignored`.

## Performance

A 1000 x 760 area map takes about 0.7 s and a 900 x 900 globe about 0.5 s (measured on a 4-core cloud
machine; it scales with cores). Area maps over 350,000 pixels sample the ground every second pixel and interpolate.
