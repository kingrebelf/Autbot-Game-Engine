# World-look audit: what the planet still lacks against "indistinguishable from reality"

Date: 2026-12-06. This is the companion to [AUDIT.md](AUDIT.md), which covers engine features (audio, input,
physics, UI and so on). This one covers only how the world looks and behaves, from 5 feet to orbit, judged from
fresh renders of the default planet on the V100 (High, 1920x1080) at night, dusk, dawn, noon from 400 m, the
shore, and 200 km up.

## What holds up

- Daylight meadow and forest from 2 m to about 500 m: trees, bark and ground relief, grass, cloud shapes.
- Sunrise light (golden light and mist at 06:10).
- Biome variety: 26 Earth biomes placed by climate, dry biomes now dry, flora and terrain dials.
- Art styles, including real low-poly shapes.

## Gaps, most visible first

| # | Gap | What the render shows | Recommendation | Priority |
|---|---|---|---|---|
| W1 | **Night** | 23:30 looks like a blue-tinted afternoon: bright white clouds, green grass, no stars, no moon glow from the ground. Auto-exposure lifts night to day. | Cap how far exposure may lift a dark scene, so night is dark; desaturate toward blue-grey as light falls (the eye loses colour in the dark); stars, Milky Way band and planets visible from the ground and dimmed by moonlight and haze; clouds lit by the moon only. | P0 |
| W2 | **Twilight** | 20 minutes after sunset the sky is plain dark blue with white clouds. No afterglow, no pink cloud undersides, no Earth-shadow band. | Twilight sky from the sun below the horizon (multiple scattering term or a fitted twilight model); clouds lit from below by the set sun; smooth hand-over to night. | P0 |
| W3 | **The planet from orbit** | From 200 km it is one flat green ball with lakes. No oceans or continents, no cloud layer seen from above, no visible deserts or snow apart from a thin pole, stars are square dots. | Default planet with real oceans and continents; biome ground colour and snow carried to the far terrain; the cloud layer drawn from above with its shadow; round, varied stars; night side with a terminator. | P0 |
| W4 | **Weather** | Fair-weather cumulus only, always. | Weather states per climate (clear, overcast, rain, storm, snow, fog) that drive cloud cover, light, wet ground, puddles, rain and snow particles and wind. Listed as item 6 in AUDIT.md; the sky side belongs here. | P1 |
| W5 | **Water** | Open water is a smooth tinted sheet. No shore foam or breaking waves, no wet sand, no rivers or waterfalls, no swell with wind. | Wind-driven wave spectrum with whitecaps; shoreline foam and wet band; rivers carved downhill into the terrain with flow; waterfalls where they cross cliffs. | P1 |
| W6 | **Wind and motion** | Stills look fine; in motion the world is mostly still. | Wind gusts crossing grass and crowns as visible waves, falling leaves, drifting pollen and dust, cloud shadows moving over the land. | P1 |
| W7 | **Life** | No animals at all (`fauna_scale` is reserved but unused). | Birds first (flocks, soaring raptors, waterfowl), then insects near the camera, fish under water, then grazing herds by biome. Procedural shapes and animation. | P1 |
| W8 | **Far terrain** | From 400 m the grass plain is a blurred green, forest canopy is one tone, and mountains are smooth green cones. | Far-field detail: macro colour variation, tree-shadowed canopy texture, rock and scree on steep far slopes, snow line by temperature, erosion gullies on mountains. | P1 |
| W9 | **Seasons** | Always the same summer. | Seasons from the planet's axial tilt and orbit: leaf colour and leaf fall, snow cover, dry and wet seasons in the tropics. Item 19 in AUDIT.md. | P2 |
| W10 | **Light effects** | No sun shafts through trees or cloud gaps, no rainbow, no lightning, no aurora. | Volumetric shafts in mist and under canopy; the rest follow weather. | P2 |
| W11 | **Geology variety** | One rock type everywhere; no caves, arches, sea stacks, glaciers, volcanoes, river deltas or dune seas beyond the hot desert. | Rock type by region (granite, limestone, sandstone, basalt) changing colour, jointing and landforms; add landform generators one at a time. | P2 |
| W12 | **Small known flaws** | Minimap renders near white in bench captures; some side views hide the player; kapok thorns, date-palm leaf bases and spruce outline are crude; sand ripple moiré. | Fix as they are touched. | P3 |

## Plan

Work goes top down. W1 and W2 are one piece of work in the sky and exposure code and start now. W3 follows,
then W5 and W8 with the terrain work, then W4, W6 and W7.

| Item | Status |
|---|---|
| W1 Night, W2 Twilight | done (first pass: dark nights, stars from the ground, afterglow, Milky Way band; clouds lit from below at dusk still open) |
| W3 Planet from orbit | partly done: clouds and weather systems from above, day and night side, terminator. Open: biome colours and snow far away on biome-mix planets, city lights, cloud shadows from orbit |
| W5 Water | partly done: shore foam, chop that grows with the `wind` setting, whitecaps above a fresh breeze. Rivers are carved into the terrain (a `river` recipe layer: channel, banks, flood plain, valley, water above sea level that follows the land down to the coast, flow ripples; `is_water`, swimming and `find_sites` know them) and shores have a wet-sand band. Open: real swell (moving geometry), waterfalls, a tributary network, river water for physics bodies and the nav map |
| W4 Weather | partly done: `cloud_cover` and `rain` settings and `weather` presets (clear, fair, cloudy, overcast, drizzle, rain, storm, fog) with grey light, falling rain and wet ground. `weather changing` (setting `weather_auto`) lets fronts come and go with the clock. Storms carry lightning (`lightning` setting): the flash lights the land and the channel shows. Snow falls and lies (`snow`, `snow_cover`, presets snow and blizzard). Open: snow depth and drifts as geometry, footprints, thunder, puddles, splashes, rain sound, weather by climate and place (it is one weather for the whole planet now), changing weather on by default |
| W7 Life | started: bird skeins and soaring raptors in the daytime sky. Open: birds near the ground and on water, insects, fish, herds, `fauna_scale` hookup |
| W6 Wind and motion | started: gusts travel downwind over grass (bend and a paler sheen) and lean and shake tree crowns. Open: gusts on far grass, falling leaves, pollen and dust |
| W8 Far terrain | partly done: drifts of dry, rank and thin ground from 50 m to kilometres, tone drift and relief of the far canopy, an alpine zone of scree and rock above a lower tree line, a snow line that reaches down gullies, gullies and ribs on far slopes. Open: single crowns in the far canopy (the canopy layer starts beyond the tree distance, where a crown is under a pixel), gullies are shading and material only, the silhouette of far mountains is still the smooth mesh |
| W10 Light effects | partly done: thick fog now hides the sky as well as the land. sun shafts through trees were already there but too faint to see; mist now thickens when the sun is low and in rain, so they show at dawn and dusk. Lightning is in (see W4). A rainbow stands opposite a low sun in light rain. Open: shafts through cloud gaps, rainbow in front of the land (it is drawn on the sky only), aurora |
| W11 Rock types | partly done: (mountain types: alpine ranges, old rounded mountains and crags by region on the earthlike planet, see PROCGEN.md; open: no cirque lakes or glaciers, snow lies smooth over the ridges, crags are steps in the height field without overhangs) (second pass: granite slabs and basalt columns have shaded relief, cliffs seen from above are no longer black, far rivers are tinted as water; still open: basalt on faces under about 60 degrees reads as blocks and not as long columns, the relief is shading only (no silhouette), sandstone laminae do not show beyond about 10 m, the border between two rocks is a plain blend over a few hundred metres) four rocks by region from the seed (granite, limestone, sandstone, basalt; `rock_kind` in terrain.wgsl, twin `BodyData::rock_kind`), each with its own colour, bedding, joints and roughness on cliffs, far slopes, scree and shingle; `rock` in `query_terrain`. Not done: loose boulders and stones (veg.wgsl) keep their old grey, the terrain's shape does not follow the rock (no tors, karst or mesas), granite still reads smooth from mid distance, basalt columns are a pattern on the face rather than relief. |
| W9 Seasons | partly done: ground and far forest follow the season. `season` setting (0 spring, 1 summer, 2 autumn, 3 winter, blends and wraps) and `season_auto` (follows the home planet's orbit). Broadleaf trees and shrubs leaf out, turn tree by tree in their species' colours, drop their leaves and stand bare in winter, near and far (impostors) alike; conifers and tropical and desert plants stay green; grass, ferns and flowers go to straw and back. Open: the far canopy layer beyond the tree distance and the ground under the grass stay summer green (terrain shader), so do trees in the last third before the tree distance, which blend into that layer; one season for the whole planet (no hemispheres, no dry and wet seasons, no climate limit on leaf fall); snow is not tied to winter; no falling leaves in the air or leaf litter that grows in autumn; low-poly style changes colour and loses whole crowns |
