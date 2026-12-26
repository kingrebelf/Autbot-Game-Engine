# Procedural generation

Nothing in the world is stored: terrain height, forest density, every tree and every blade of grass are computed
from positions and seeds. This page explains the pieces you can change, and walks through defining a new planet.

![The example planet Aqua, defined with the recipe on this page](images/custom_planet.jpg)

## Contents

- [How terrain is generated](#how-terrain-is-generated)
- [Terrain recipes](#terrain-recipes)
- [Terrain shape](#terrain-shape)
- [Biome rules](#biome-rules)
- [The biome library](#the-biome-library)
- [The built-in presets](#the-built-in-presets)
- [Tools](#tools)
- [Scatter rules](#scatter-rules)
- [Worked example: the planet Aqua](#worked-example-the-planet-aqua)
- [Terrain edits](#terrain-edits)
- [Things to know](#things-to-know)

## How terrain is generated

A body's surface height at a point is `base + layer 1 + layer 2 + ...`, in metres above the body's datum radius.
Each layer is one noise function with a size (wavelength), a strength (amplitude) and a few shaping options.
The list of layers is the body's **terrain recipe**. Everything below `sea_level` is under water.

The recipe is evaluated in two places that must agree exactly:

- on the GPU (`shaders/planet.wgsl`), to displace terrain vertices, shade the ground and place vegetation
- on the CPU (`src/procgen.rs`), for collision, `query_terrain`, `find_sites`, scripts and entity snapping

Noise is sampled in three dimensions on the sphere, so there are no seams or poles in the terrain. The mesh is a
cube projected onto a sphere: six quadtrees, one per cube face, split until the patches near the camera are
about 32 m across, each drawn as a 32 x 32 grid.

![Terra from 700 m: forest, meadows and hills from one recipe](images/aerial.jpg)

## Terrain recipes

    {
      "base": 95,
      "sea_level": 40,
      "layers": [ { ... }, { ... } ]
    }

`sea_level` can be left out or `null` for a body without water. There can be at most 12 layers.

### Layer fields

| Field | Default | Meaning |
| --- | --- | --- |
| `name` | `""` | a label; needed if another layer uses this one as a mask |
| `noise` | `fbm` | `fbm` (smooth rolling noise), `erosion` (noise that is flattened on slopes, giving ridges and valleys), `ridged` (sharp crests), `craters` (bowls with rims), `alpine` (0..1: ridged ranges with sharp crests, spurs and smooth valleys between; see Mountain types) or `crag` (0..1: rock outcrops and cliff bands; see Mountain types) |
| `wavelength` | 1000 | size of the largest features in metres. Snapped to the nearest size the generator supports, so `get_body` may show a slightly different number than you set. |
| `octaves` | 4 | levels of detail, 1 to 12; each one adds features half the size of the previous |
| `seed` | 0 | changes the pattern of this layer only |
| `amplitude` | 100 | metres of height the layer adds; negative carves |
| `bias` | 0 | added to the noise value before it is multiplied by `amplitude` |
| `remap` | `none` | reshapes the noise value: `none` leaves it at -1..1; `unit` maps it to 0..1; `smoothstep` gives 0 below `lo`, 1 above `hi` and a smooth ramp between; `valley` gives 1 where the noise is near zero (`|value|` below `lo`) and 0 beyond `hi`, which draws thin winding lines |
| `lo`, `hi` | 0, 1 | the thresholds of `smoothstep` and `valley` |
| `power` | 1 | raises the remapped value to this power (values below 0 become 0); above 1 it sharpens peaks |
| `mask` | `""` | name of an **earlier** layer; this layer is multiplied by `mask_bias + mask_scale * that layer's value` |
| `mask_bias`, `mask_scale` | 0, 1 | see `mask` |
| `op` | `add` | what the layer does with its value, see below |
| `target` | 0 | for `blend`: the height to pull the ground towards, in metres relative to sea level. For an `alpine` layer: the share (0 to 1) of the mountain layers before it that the range replaces |
| `blend_lo`, `blend_hi` | 0, 0 | for `blend`: if `blend_hi` is greater than `blend_lo`, the blend only acts where the ground is within this band of heights above sea level (fading in from `blend_lo` up to `blend_hi`); if it is less, the band works the other way round: the blend acts in full below `blend_hi` and fades out up to `blend_lo` (filling basins). For a `crag` or `alpine` layer: it comes in between these two heights above the sea (none on the sea bed) |

### Layer operations

| `op` | Effect |
| --- | --- |
| `add` | `height += amplitude * (value + bias) * mask` |
| `mask` | adds no height. The value is kept so later layers can name it in `mask`. Use it to say *where* something happens. |
| `blend` | pulls the height towards `sea_level + target` by the layer's value (0 = not at all, 1 = fully). With the `valley` remap this cuts dry valleys and canyons. |
| `river` | cuts rivers with water in them along the lines where the layer's noise is zero. See "Rivers" below. |

### Rivers

A `river` layer draws rivers along the zero lines of its noise (use `fbm` with 2 octaves: every octave costs frame
time on all of the land, and the layer adds the small bends itself; the wavelength sets how far apart the rivers
are, 7 km gives one every few kilometres) and bends them with meanders of 100 to 500 m. The river's water level
follows the broad land (the layers 12 km and wider) down to the sea, so it runs downhill over long distances and
arrives at sea level at the coast. The layer cuts a bed below that level, leaves a low bank and a flood plain beside
it and opens a valley through higher ground. The same code runs on the CPU and in the shaders, so `is_water`,
swimming, `find_sites`, trees and grass all know the river. Its fields mean:

| Field | Meaning for `river` |
| --- | --- |
| `lo` | half the width of the water at the coast, in metres (Terra: 11). Rivers narrow to about a third of it far inland. |
| `hi` | half the width of the valley beside the flood plain, in metres (Terra: 110). Deeper ground gets a wider valley. |
| `target` | the river's level against the broad land, in metres (Terra: -32, so 32 m below it; where the broad land is lower than that above the sea, the river is at sea level). |
| `bias` | the depth of the water in the middle, in metres (Terra: 2.6). Narrow reaches are shallower. |
| `mask`, `mask_bias`, `mask_scale` | where rivers are allowed. Terra uses the mountain mask turned round, so rivers end where the mountains begin. |

**Waterfalls.** Once a river is more than about 10 m (times `relief`) above the sea, it runs in steps: level for a
stretch, then a drop of 7 m (times `relief`) at once over the last 1.5% of the rise between two steps. Where the land
is steep the drop is a fall over a cliff, with a sheet of white water, a plunge pool below it and mist at its foot
near the player (the `waterfall_mist` particles); where the land is gentle it is a run of rapids.

**Tributaries.** A second network of lines (the zero lines of a noise half as wide as the river's, so they come
about twice as often) joins each river in the hills (once it runs some 10 m above the sea; none on the coastal plains) from one side: a tributary runs from the river out to some 900 m away,
on the side the river's own winding picks (it changes every few kilometres along the river), and ends in the river in a fork. The GPU draws tributaries only within about 1.5 km of the camera (they fill in from 1.1 km out), so the far land shows the main rivers alone; the CPU (collision, queries) always has them. Terrain nodes carry two flags worked out on the CPU (`BodyData::river_flags`): no river layer in reach (the shaders skip the river layer) and no tributary in reach (they skip the tributaries).
It is narrower than the river and only ever cuts down, so it opens into the river's channel without filling it, and
it rises at a source where it fades out. Its water level follows the same land as the river's, so the two meet level.

**Gullies.** Bodies with a river layer have gullies cut into the hillsides (`src/gully.rs`, twin `gully` in
planet.wgsl, applied once after the layer loop in all three copies of it, before the broken crests): four orders, 128, 64, 32
and 16 m apart, each a stripe noise that runs down the slope of the ground as it stands with the coarser orders in it,
so a finer gully turns down the wall of a coarser one and ends in its bed. The network branches uphill and joins
downhill, and the joined gullies are the deeper ones (each order is 0.6 as deep as the one above it, and a sixth of its
spacing on a slope of one in five). The slope they follow is that of the erosion layers' octaves 256 m and wider
(`erosion3g`), so the gullies follow the hills, not every knoll; there are none on ground flatter than about one in
fifty, in the 60 m above the sea (so that a gully never cuts a dry pit below sea level), on an alpine range, under a slope cap (`max_slope`, which could not hold them; as for the broken crests), or on bodies without a river layer. They scale with the relief like every other height (the river layer carries the relief knob), and the shape field counts them as rugged ground: the ruggedness knob takes hold of them, and the broad land that picks a place's biome does not see them. Each order is a phasor noise on a square lattice in the plane
of the cube face (the four corners round a place each give a wave across the slope with a random phase and strength, and
the place takes the phase of their weighted sum), blended over 300 m at the cube's edges, so the stripes stay whole and
no lattice shows. The bed is narrow and the ribs between broad and round. They are scaled by one minus the rivers'
share of the place, so a gully runs down into a river valley and dies out on its floor. The terrain's vertex shader carries no copy of the gully: code that is only
present there costs even where it does not run, so `const GULLY_INLINE` in planet.wgsl is swapped to false for
the terrain and water modules (`renderer::planet_for`). Instead `gully_bake.wgsl` bakes each order's height and bed
once per node on the node's own 33 x 33 grid (the full recipe, as the CPU has it), when the node is new; only nodes
with cells up to 70 m get a place (`GULLY_SLOTS` = 1536, about 27 MB; farther nodes have no gullies, the gullies'
reach being 8 km), and the vertex reads its point (`gully_at` in terrain.wgsl), fades out orders finer than twice its
detail limit, and takes the gully's slope from the grid for the normal's two neighbours. The 16 m order is left out
within 55 m of the camera (in full from 80 m): grass hides it at eye height, and steep rills underfoot cost the walk
most. The CPU leaves that order out everywhere, so the walker, the grass and everything near stand on the ground as
drawn; things farther off may sit up to about half a metre from it. The ground's material takes
its slope without the gully walls (`VOut::slow.z`): steep gully walls made it lay soil, scree and rock close up,
which cost more than the gullies themselves; the light keeps the full normal. The water's bed has none (none reach
the sea, and the rivers cut them away). The CPU and every other shader apply them inline. The
vertex hands on how much of a gully bed it is (`de.w`), and the ground makes the beds ranker, stonier or darker and the
ribs drier.

Things to know: a river is one layer with one water level per place; the water level rises and falls with the broad
land, so a river can have a low stretch between two higher ones; where the real ground is far below the river's level (a hollow, a lake basin)
the river stops and the hollow keeps its own shape; a river beside a lake or the sea can spill into it over a short
steep stretch. From more than about 6 km away a river's water is not drawn (the far terrain grid is too coarse
for a channel), only its bed. `valley_depth` 0 removes rivers, and `relief` scales their depth with the land. Physics bodies, the
agent's ray casts and the nav map still take the sea level as the only water surface.

Where a river meets an alpine belt, the river's cut stops holding the range down towards the belt's axis
(`belt_source`), so the range stands over the valley and the river comes out of the mountains instead of cutting a
slot through them. It costs nothing per frame: the region is worked out for the range anyway.

**Deltas.** On some coasts (a 32 km field, about a third of them) a river fans out where it meets the sea
(`src/delta.rs`, twins `delta_reach` and `delta_cut` in planet.wgsl, called from the river layer in all three
copies of the layer loop). The fan runs from where the broad land stands 5 ks above the sea (the apex) out to where
the sea bed lies 7.6 ks under it (a lobed front), so it is as long as the shelf there is gentle, and widens from the
river's own width to 0.9 to 2.7 km either side of the line (a lake's fan a sixth of that), with frayed sides, so a
sea's fan is about as wide as it is long; its silt plume keeps the width it had at a third less (its reach sets the
nodes' bounds). The fan and its channels follow the
river's line with its bends damped down the fan (the bends wind so much that lines beside the river close into
rings, which drew round pools, round holes in the fan and ring channels), and the whole fan sways from side to side
down its length with a 1 km noise, so a straight river line gives no straight strip. Its sides fade out with noise
by 1.32 times the fan's widest plus 45 m from the line without its bends, inside the river code's reach (now 480 m
wider, from the bent line, where the river's line stops being worked out: the fan used to end there in a long
straight line), and its front is lobed by noise too.
Inside it the ground is pulled to low
bars 0 to 1 m (times the relief) above the sea, lower towards the front, with lagoons in old channels: long, winding
pockets drawn out down the fan with ragged edges (a noise in the fan's own frame, narrow across it, long along it),
cut by distributaries: a split tree three deep that opens along the fan, unevenly, with one split in five left out,
channels 30 to 55 m wide and about 1.8 m deep, with low levees. Hills standing more than 4 to 10 ks above the sea
keep their shape. The fan (`River::delta`, `g_delta` in the shaders) sets the biome: reed marsh where it is
temperate and wet enough, mangroves where it is warm and wet, and in the cold or the dry bare wet mud flats; no
beach, rocky shore, willows, peat or lava on it. Reeds (tall grass) stand out into its shallows to 0.45 m deep, the
mangroves to 0.7 m. A fan has few pools of its own (a mangrove's many read as a grey speckle of mirrored sky
from a few km up). The water off the mouth carries a khaki-brown silt plume that fans out from the mouths and
drifts along the coast one way or the other with a current (a 16 km field), widening as it goes and fading out to
sea by about 1.5 times the fan's length, solid near the mouths and in feathered streaks drawn out along the coast
towards its edges (water.wgsl: the streaks are drawn in the plume's own frame, metres along the coast and how far
out, from `g_plume_c`); it also makes the water cloudy. On the fan's channels the silt varies along the channel in patches (60 m and 15 m
noises), and there is no surf-line foam on their still water (it drew evenly spaced white dashes down each channel,
like a road's centre line). A fan holds little snow, winter cover or snow line: its wet mud and reeds read as mud
flat and marsh, not as a white crust. From a few hundred metres off the fan's fine relief gives way to the
ground's own normal and its wet sheen spreads (rougher), and so do pools and the wet band anywhere: each tiny bump
or pool caught the sun alike and a mud flat glittered with white specks. Cost: the delta and plume code is compiled out of the
lean terrain and water pipelines with the volcanoes' (`DELTA_CODE`, renderer::DELTA_OFF). A node a fan or plume may
reach (bit 16 of its info clear, `BodyData::delta_clear`: broad land in the band, the coast's field, a river's line
near) takes the same lean pipeline built from a module with the deltas but without the volcanoes (`Terrain::variant`
4 to 6; one near a volcano too takes the full one), and so do its shadow cascades; its water takes the full water
pipeline; the terrain works the fan out at a vertex only and pulls the two neighbours it reads for the normal to the
same height (one call instead of three: the code cost even where it did not run); the plume is worked out only for
the water's colour pass. On a shaped body the bake slots moved to bits 17 to 30 of a node's info (since karst, 17 to 29: bit 30 marks the nodes karst can reach). Lake deltas: where a river enters a lake (the broad land under the sea's level, so the lake's bed; lakes share the sea's level) the same code builds the fan at lake level from the river layer's ground (`delta_reach`'s `h`) instead of the broad land: a narrower fan (`wk` 0.3; on a likely big lake, where the broad land is low, 8 to 24 ks above the water, up to 0.57, and its apex up to 5 ks above the water instead of 2.5, so the fan is about twice the area; `lb` in `delta_reach`), its bars standing 0.45 ks higher (no tide; the reeds stand on them) and only a quarter of the plume. `delta_clear` accepts a node in the lake band too (`River::hpre` near the water), and a delta river's reach is at least 540 m. Not done: a lake fan takes mangroves in the tropics (the biome code has no lake flag), a lowland river near lake level can get a narrow marsh ribbon, lake fans are still small (a few hundred metres; the lake's size is guessed from the broad land, not measured), a fan where the river line runs along
the coast is still a long narrow strip (its sides now sway and fray), the fan's shape follows the land's contours, so on a ragged coast it is ragged too.

A typical recipe has one or two very large layers for continents, a `mask` layer that marks mountain regions,
a strong `erosion` or `ridged` layer multiplied by that mask, and small layers for hills and ground detail.

### Mountain types

The `earthlike` preset has three kinds of mountain, chosen by place from the seed. One field per body
(`rugged_region`) draws mountain belts: they follow the zero lines of a noise 65 km to the cell, so a belt is some
15 km wide and runs for hundreds of kilometres, winding and forking. Inside a belt the mountains are alpine ranges
and the hills have crags; outside, the mountains are the old rounded ones and the hills are smooth.

- **Alpine ranges** (`alpine` layer, noise `alpine`): ridged ranges with sharp crests, spurs, horns and smooth
  valleys between, standing in place of most of the older domes (`target` 0.7). A belt has a main crest
  (`belt_crest`, `belt_core`): across the belt the layer's ridges stand up to 40% higher, on the axis 110% higher
  on ground a fifth of the amplitude up, so the divide is one line of peaks and cols with spurs to both sides
  (the layer's value reaches 1.93 at most). Near the axis the range needs less of its mask (`ALPINE_JOIN`), so it
  runs on between the massifs, and it comes in 270 m lower there: whole from 50 m above the sea, fading over the
  250 m below it, so it crosses lowlands, lakes and shallow straits (only where the land the mountains stand on
  is less than 60 m under the sea). A river that meets a range crosses it in a water gap. The range's valleys go down to the land the mountains stand on and no lower; outside the belts it comes in between `blend_lo`
  and `blend_hi` metres above the sea, and it never lowers land under the sea.
- **Old rounded mountains** (`mountains` layer): everywhere outside the belts, which is most of the mountain country.
- **Broken crests** (no layer: `crest_breakup`, after the layers, on every planet whose recipe has an `alpine`
  layer): the upper parts of all mountains, alpine or rounded, carry notches, cols and gully cuts, V-shaped grooves
  along the zero lines of four octaves from 2048 m down to 256 m, with a tooth here and there between them, so a
  range stands against the sky with a ragged line from far off too. They grow with the height the mountains have
  at a place (none below 300 m of mountain, whole from 1100 m) and cut as deep as a fifth of it (at most 450 m);
  only on land 100 to 400 m or more above the sea. The terrain shader fades each octave out with distance by its
  width, as it does the noise octaves, so the line keeps the notches the grid can show and nothing pops between
  levels of detail; `query_terrain` and collisions have them in full. The relief and mountain_height knobs scale
  them with the mountains; a slope cap turns them off.
  From 600 m above the sea the same function also raises the land (at most 0.95 of `CREST_HORN`, 900 m, in practice
  under 300 m): horns where its 1024 m and 512 m octaves are high, saddles between them.
  Lower ranges have them as well (whole from 450 m of mountains), with sharp edges along the finer octaves.
  ![Horns and canyon walls](images/peaks_and_canyon_walls.jpg)
  ![The start world's mountain before and after horns on lower ranges](images/summits_before_after.jpg)
- **Ranges of simulated planets** (`range_shape` in `src/procgen.rs`, only on bodies with a planet map): the map lifts
  a mountain as one broad, smooth cone. From 120 m above the sea, and fully from 450 m, `range_shape` takes the place of
  the broken crests there. It lowers the smooth dome a little and lays `ribs` (`src/gully.rs`) on it: ridges and valleys
  1024 to 128 m apart that run down the map's own slope (`GeoAt.g`), each size turned by the faces of the size above it,
  so side ridges branch off the large ones and the summit is where they meet. Land below 120 m keeps its height to the
  centimetre. The turn is a fixed share of the slope: were it the slope of the larger ribs itself, the small ones would
  spin round within a few metres on gentle land and tear the ground (test `ribs_do_not_tear`).
  Where crests of several sizes and a rib peak at one point they would add up to a thorn, so the upper part of the sum is
  pressed together. On slopes the rock lies in beds (`bench`): walls and benches in turn, about 46 m and 15 m thick, which
  dip and come and go along a face.
  Where the drawing grid is too coarse for a bench, the light leaves it out (`g_bench` in the shaders) and the ground
  shader paints the ledges.
  The biomes are shared out over the map's land without any of this (`census_body` in `src/biomes.rs`), so a new shape of
  the summits does not move a forest elsewhere.
  ![The start world's mountains before and after ridges and valleys](images/ranges_before_after.jpg)
- **Noise for the look alone** comes from a volume (`groundtex::noise_volume`, `tnoise3` in terrain.wgsl). What Rust or another
  shader works out as well (heights, the mosaic grass and plants follow) must keep using `vnoise3` and `fbm3`.
- **Far slopes** (look only, terrain.wgsl): beyond 260 m open slopes carry boulders and shrubs with shadows
  (`strewn`: one candidate per 8 m and per 32 m cell), drawn as balls along the line of sight until a pixel is wider
  than they are. Rock walls get dark clefts down the fall line (`cleft`), and snow is blown off in streaks.
  ![Far slopes before and after](images/far_slopes.jpg)
- **Cirque lakes** (no layer: `tarn_cell`, `tarn_level`, `tarn_shape` in procgen.rs, twins in planet.wgsl; after
  the layers and the broken crests, on the same planets): small round tarns, 55 to 110 m across the water, in bowls
  high in the alpine ranges. One candidate place per cell of a 2048 m lattice; a tarn lies there if the alpine range
  is strong (share over 0.6), high (700 m of mountains, 1200 m above the sea), no river cuts it, and the place is a
  hollow or a bench, not a spur or a summit (the ground 3 radii round it, at the first 4 octaves, is no lower than
  the middle on average and nowhere more than 2.5 radii below it). The water is level at the middle's height at the
  first 4 octaves (the same at every distance) less 0.3 of the radius, and only if the ground at full detail there
  is no more than 12 m (`TARN_PERCH`) under that level: finer layers can cut the land far lower than the first
  octaves show, and the water would then stand over it as a column (test `tarns_not_perched`); the ground is a bowl under it, a rim a few
  metres above it out to 1.3 radii, and blends back to the layers by 2.6 radii. `query_terrain` and `is_water` see
  the water (the node's water bit is set over it); it is drawn dark teal and clear in the shallows. Rare: a handful
  in a range. The CPU finds the lakes within 30 km of the camera (at most 48, `Terrain::tarns_near`) and hands them
  to the shaders with the terrain edits; beyond that they are not drawn (a few pixels at most).
- **Volcanoes** (no layer: `Volcano`, `find_volcanoes`, `volcano_shape`, `volcano_lava1` in procgen.rs, twins in
  planet.wgsl; after the tarns, on planets that are not `earth`): `BodyData::find_volcanoes` tries 900 seeded places
  and keeps up to 3 on alpine belts (alpine weight 0.5 or more, ground 400 m above the sea; 3 in 4 stratovolcanoes)
  and up to 2 in deep ocean (500 m under the sea there and on a ring 30 km round; shields), 4 foot radii apart, sized
  by the planet's radius: stratovolcanoes 8 to 11 km in foot radius and 2.6 to 3.6 km high with a concave cone
  (h (1 - u)^2.5),
  shields 15 to 22 km and 1.4 to 2.2 km with a smoothstep dome (island tops 0.9 to 1.8 km above the sea). The base
  is the mean raw height round the foot; the cone is blended over the land from 0.85 to 1.25 foot radii, and from
  half way down the land's own peaks stand out where they rise above the apron (`volcano_shape` takes the layers'
  height). A summit crater (7 or 9% of the radius) with a small lip and a notch in the rim at a seeded bearing
  (`volcano_notch`); ribs and sharp-bedded gullies are value noise of the bearing round the middle (`volcano_rib`),
  the bearing warped by a noise of bearing and distance out (`volcano_n2`) so the lines wander: fine rills (46 cells
  to the turn) high up give way to broader gullies (21) from about a third of the way down, so they seem to merge
  downhill, a few of those are cut deep (barrancas), and one side from the seed is more worn (`volcano_side`: cut
  deeper, and the woods climb higher on it). Up to five cinder cones on the apron, 0.45 to 0.85 out and a few
  hundred metres across with a small crater (`volcano_cinders`). No river's water stands on a cone (its level is
  taken under the cone's ground). The lava tongues are value noise of the bearing, 6 and 12 cells. No cirque lake
  lies on a volcano (`tarn_level`). The ground is shaded in terrain.wgsl (`volcano_cone` gives how far out on a cone a pixel is): grey ash over the
  upper cone with the basalt of the lava field, snow taken off it but for a summit cap (none in an active crater)
  and the gully beds, ragged at its edge with patches of snow below it, rusty scoria in patches, on the cinder cones
  and round the crater; inside the crater grey to black walls in nearly level beds of lava and ash of uneven thickness, broken in places, with talus at their foot, a dark floor and
  less sky light; no glacier ice and no far woods there. The
  climate's lava noise is raised near the top with tongues down the flanks, which picks the `lava_field` biome
  (basalt, no trees). About one in four is active (at least one per planet): a lava lake of dark cooled crust plates with
  thin glowing seams between them, most of each seam crusted over, a few brighter fresh patches and a shore that
  glows in places (it reads by day), the foot of the walls lit faintly red by it, and
  on some flanks thin dull red to orange cracks glowing through the crust at night (the zero lines of a noise, most
  of them hidden) (`volcano_glow` in
  terrain.wgsl; shading only, no plume). The CPU hands the volcanoes to the shaders in the stamps buffer after the edits
  and tarns, only those whose summit can rise above the camera's horizon (each one costs every height the GPU
  works out); the chunk bounds include the cones so nothing pops. Nodes no volcano reaches draw with terrain pipelines
  built without the volcano code (`VOLC_CODE` made a constant, `renderer::VOLC_OFF`; bits 3 and 7 of a node's info,
  see `Terrain::variant`), and above 15 m, where every node takes one pipeline, the frame does so unless a node is
  near a volcano: code in the terrain shader costs even where it does not run (about 0.9 ms in cruise here).
- **Glaciers** (shading only: `glacier_field` in planet.wgsl, applied in terrain.wgsl): bluish-white ice in the
  hollows and valleys of the alpine ranges where the place is cold (the ice reaches down to where the climate is as
  warm as tundra, 0.32; the firn is all white above where it is as cold as the ice sheet, 0.06; on a planet without
  biomes from 350 m below the snow line). A hollow is found from the alpine layer's first 3 octaves at every distance
  (so nothing pops): how far the place lies below the mean of 4 places 350 m round it, less the range's own bulge
  measured 1100 m round. The ice needs a deeper hollow the warmer it is, so it fills the cirques and narrows down the
  valleys to a dirty snout with grey braided outwash below; it has rubble along its margins and medial moraines,
  crevasses across its flow where it steepens and at its edges (a darker, bluer tone from afar), and none on cliffs
  or among trees. The height of the ground is not changed and `query_terrain` reports the ground's biome.
- **Crags** (`crags` layer, noise `crag`): outcrops, tors and bands of cliff 10 to 45 m high near the axis of a
  belt, on hills and mountains alike, in groups about a kilometre across; none in a river's valley or on the sea bed.

An `alpine` or `crag` layer's mask counts as 1 at most. Both are left out of the broad shape of the land that the
climate reads, so adding them does not move a planet's biomes. Steep faces of all three are bare rock of the local
rock type; far slopes of an alpine range show rock from gentler angles, and snow does not lie on faces steeper than
about 40 to 55 degrees. A slope cap (`max_slope`, or `cliffiness` below 1) lowers alpine ranges like other
mountains, keeps them to their mask (no main crest, and rivers keep their course) and holds crags down to walls the cap allows
(a wall is about 4 m wide, so a cap of 30 degrees leaves steps of about 2 m). The cap that counts here is the
body's own, not a per-biome one.

Cost: a terrain node that no belt touches is flagged by the CPU (`BodyData::mountain_clear`, bit 13 of the node's
info, like bit 14 for rivers) and its vertices skip both layers without reading the field.

### Canyon country

Biomes can ask for canyon country with `mesas` (0 to 1) in the biome table: `canyonlands` 1, `rocky_desert` 0.75,
`semi_arid_shrubland` 0.5. It sets the cliffiness of the biome's land to 1 + 2 x `mesas` unless the shape rules
give that biome a cliffiness of their own. At full strength (cliffiness 3) the land is a tableland 120 m above the
country round it, with mesas and buttes on top (80 m, some with a second tier of 60 m), trunk canyons along the
zero lines of an 8 km noise and side canyons that branch off them (a rim wall of 70 m, a bench, an inner gorge of
70 m). The walls are broken: alcoves 100 m across move the line of a wall, gullies cut back into it along the zero
lines of a 30 m noise, and the lower two fifths of each cliff is a talus slope that reaches out in cones. Walls are
stepped into level beds 10 to 24 m thick; two in three are hard (a cliff with a ledge on top), the others weather
back to plain slopes. The terrain shader gets two values with the height (`g_wall`, `g_cany`: on a wall, and how
far down in a canyon): walls are rock and scree without turf, and from far off the floors are darker and the walls
banded. Rivers keep their level, so a river that crosses the tableland
runs in a canyon of its own. The rock of canyon country is shaded as sandstone whatever the region's rock is
(`query_terrain` still reports the region's rock). Under a slope cap there is no uplift and there are no canyons.

Natural arches (`src/arches.rs`) are placed rock, not part of the height field. The planet is cut into cells of
about a kilometre (the cube-face lattice of the forest); a cell in canyon country tries for one arch with a chance of
half its biome's `mesas`. The spot is found by rule: a point with a drop of 18 m or more within 70 m and level ground
behind it; the fin stands just inside the rim, along it, where the ground under its level top varies by less than a
quarter of its height (else a smaller size is tried). Two in five are windows 2 to 6 m wide through a thick fin, the
rest arches with spans of 8 to 60 m (small ones more often), from 12 shapes (opening height, bridge, piers and
thickness per metre of span). Both ends slope into the ground at about 45 degrees, so a walker climbs onto the fin
from either end, crosses the bridge and walks under it; the same shape gives the mesh and the collision. They are
drawn with the entities to 12 km (a coarser mesh past 700 m), coloured in buff and red beds with varnish streaks.
`cargo test --release arches_map -- --ignored --nocapture` lists the arches round a site. Trees, shrubs, stones and litter that
would stand in a fin or under its span are taken out when a forest tile is made (`arches::clear_tile`, for tiles
under 2.6 km across), with an apron of 2.5 m plus 6 % of the span, and 6 to 24 fallen blocks of the region's
dry rock lie round the feet of each fin.

Sea stacks (`src/seastacks.rs`) use the same cells. A cell with both land well above the sea and water in it tries
up to 20 points in water 1.2 to 9 m deep for a group: the land must rise 10 m within 90 m of the water's edge (a
cliff, 16 to 300 m off), the shore there must not be a sandy beach, marsh, mangrove or flood plain, and the sea must
be open (6 of 12 directions water at 500 m, 5 at 1.6 km, and open water straight out at 450 m and 1.2 km), so calm
bays and inlets get none. A group is a main rock (in three of ten a sea arch along the shore, one of four arch
shapes in grey beds; else a pillar 4 to 14 m in radius and up to 75 m tall, one in five a great stack 13 to 22 m in
radius and up to 105 m: plain, leaning, tiered or a needle) with up to two stumps beside it, and off some headlands
one or two more pillars along the line of the old cliff, each standing in water all round its foot (a broad block
stands lower for its girth). Six stack shapes (a broad block, a leaning and a tiered pillar, a needle, a flat and a
ragged stump), each cut by five to seven flat joint faces that step out and in and turn a little every one to four
beds (some faces run on through), so the faces overhang, meeting in rounded arrises with chipped corners; beds of
uneven thickness that dip a little one way and wander, with ledges over recessed soft beds that pinch out round the
stack, flutes down the faces, rounded erosion, a wave-cut notch under a sharp roof at the water line, and a top
that steps down in whole beds, flat shaded at the joints and ledges. Blocks fallen from a stack or a sea arch lie in
the shallows round its foot (`seastacks::Block`, placed with it, more and bigger round a bigger stack): angular
solids cut by tilted joint planes with knocked-off corners (`block_mesh`), tumbled up to about 25 degrees, sunk a
little in the floor and standing partly out of the water (deeper water takes a bigger block; one that would lie
almost all under water, or in water over 4.2 m, is left out), drawn with the sea-rock material so they are wet and
dark at the water line. A sea arch's fin is cut the same way: a squarer section, dipping beds with a ledge cut
back at every bed's foot (deep over soft beds), blocks between joints standing a little in or out on each wall
and eased into each other, and a worn, slightly rounded top and sloping ends broken in uneven steps
(`arches::sea_top`: a fifth to a half of a bed high, sloping treads, rounded noses, the ends eroded in hollows and spurs), which walkers stand on. The colour is the region's rock (`BodyData::rock_kind`, the terrain's rock colours, a little
darker); entity.wgsl `sea_rock` textures it (and the piers of sea arches) in the entity's own frame: bed partings,
staggered joints and long rifts, grain, streaks down the faces, the wet rock up to a splash line that rises with the
wind (entity params.y, metres) with a band of weed at the foot and black lichen over it, orange and grey lichen
above, sea-bird lime on the ledges and streaked down from them (params.z, by stack), and turf on the flats where the
stack's own place is mild (`Stack::temp`; a sea arch takes the nearest stack's). Snow lies only on the ledges and the top (lighting.wgsl, by the shading normal), and none on the rock the spray wets. The water
shader makes the white water of the twelve stacks and sea-arch piers nearest the camera (`Globals::stacks`,
water.wgsl `stack_surf`, in the lean water pipeline too): broken water hugging each foot, widest on the seaward face
where the waves surge against it, and a wake line down the lee, more of both in a stronger wind; any stack further
off keeps a thin mesh rim of foam at the water line. Swimmers and walkers
are pushed off the rock and can stand on a top they reach. The same list prints them.

## Terrain shape

A recipe says what the land is made of. A body's `shape` block says how drastic or how level it is, without
touching the recipe: a few knobs, per planet and per biome, saved with the body and in scenes like `climate` and
`flora`. Every knob is 1 by default (and `max_slope` 0), and a body without the block is generated exactly as
before, bit for bit.

    autbot call set_terrain '{"body":"Terra","shape":"gentle"}'
    autbot call set_terrain '{"body":"Terra","shape":{"relief":0.7,"max_slope":35,"biomes":{"taiga":{"ruggedness":2},"prairie":{"flatness":4}}}}'
    autbot call set_terrain '{"body":"Terra","shape":null}'

| Knob | Range | Meaning |
| --- | --- | --- |
| `relief` | 0 to 3 | overall height range: every height is scaled about sea level. 0.5 halves mountains and sea depths alike; coasts stay where they are. |
| `ruggedness` | 0 to 4 | amplitude of the mid and small scale layers: hills, hummocks, dunes, small craters |
| `mountain_height` | 0 to 3 | amplitude of the mountain layers |
| `valley_depth` | 0 to 3 | how deep rivers, canyons and cracks cut. 0 = none (and no rivers); above 1 the floors get wider and the walls steeper. |
| `valley_width` | 0.3 to 4 | width of river valleys and canyons. Wide floors are easy to walk out of. Whole body only. |
| `flatness` | 0 to 4 | share of the land that is near level. 2 levels about a third of it in patches some kilometres across, 4 nearly all of it; mountains outside the patches stay as they are. Below 1 the calm half of the land gets rougher. |
| `cliffiness` | 0 to 4 | 0 gives walkable slopes everywhere (a slope cap of 40 degrees, rising to none at 1). Above 1 the land breaks into benches 70 m apart with steep risers between them: terraces at 2. Above 2 the risers narrow into cliffs, the treads level out, plains break into separate tablelands (the flatness noise lifts or drops whole blocks by a bench or more) and floors stay low: mesas at 3 and more. |
| `max_slope` | 0, or 5 to 80 degrees | a gameplay cap, 0 = off. Where the land could be steeper, mountains and hills are lowered and river cuts made shallower until it fits. |
| `biomes` | | the same knobs (not `valley_width`) for one climate biome by name; a knob given there replaces the body's value in that biome |

Presets (one table, `SHAPE_PRESETS` in `src/shape.rs`); `walkable` is the share of Terra's land under 30 degrees,
measured, with the highest ground above the sea for scale:

| Preset | What it is | Walkable | Highest |
| --- | --- | --- | --- |
| `default` | the terrain as the recipe makes it | 88% | 1,220 m |
| `gentle` (`rolling`) | rolling country: low rounded mountains, shallow wide valleys, no cliffs | 98% | 600 m |
| `flat` (`plains`) | plains with low hills, hardly any mountains or valleys | 100% | 130 m |
| `dramatic` (`epic`) | taller peaks, rougher ground, deeper canyons | 70% | 2,230 m |
| `plateau` (`mesa`) | mesa country: level tops and benches with cliffs between them, and flat-topped mesas and buttes standing on the plains | 86% | under 1,080 m |
| `playable` (`gameplay`) | slopes capped at 32 degrees, valley floors more than twice as wide: nothing traps a player | 99.7% | 370 m |

A preset can be combined with knobs of your own: `{"preset": "gentle", "relief": 1.5}`. Naming a preset starts
again from it; other fields change only what they name; `null` removes the block.

In the console: `planet shape` shows the values in effect and the walkable share, `planet shape gentle`,
`planet shape relief:0.5 taiga.ruggedness:2`, `planet shape off`, and `planet new 42 all shape:gentle flora:jurassic`.
`get_body` returns the block as `shape`, every value in effect as `shape_in_effect`, and `walkability` (the share
of the land under 30 degrees, from 3,000 sampled points). `define_body` takes the same `shape` field.

**How it works.** Each layer of the recipe belongs to a class: layers 12 km and wider are the broad land, valley-shaped
cuts are valleys, other layers of 150 m and more are mountains, and the rest is the rugged small stuff. `relief`,
`ruggedness`, `mountain_height`, `valley_depth` and `valley_width` only rescale layers, so they are written into
the compiled recipe: the CPU and the GPU read the same layers, and these knobs cost nothing. `flatness`,
`cliffiness`, `max_slope` and the per-biome overrides vary from place to place: the layer loop keeps how much of
the height came from each class, and a second step (`src/shape.rs` on the CPU, `shape_q` and `shape_apply` in
`shaders/planet.wgsl`) applies the multipliers of the place. A test compares the two.

**Things to know about shape.**

- **The slope cap is statistical, not absolute.** A cap that held at every single point would need to look at the
  neighbourhood of each point, which the GPU cannot afford per vertex. Instead the engine measures on 5,000
  points how much steeper than expected this planet's ground gets, and scales by that: at least 99% of the land
  ends up under the cap, and the rare steeper spot is within about 15 degrees of it. Check with `get_body`
  (`walkability`) or `query_terrain` (`slope_deg`).
- **Capping slopes lowers mountains.** Terra's mountains are 2.6 km wide; under a 30 degree cap they cannot be
  much more than 400 m high. `max_slope: 30` therefore gives hills where the default has peaks. For high but
  walkable mountains, give them room in the recipe (a longer `wavelength`).
- **Per-biome knobs follow the climate of the broad land,** not of the finished height, so the shape of a place never
  depends on itself. A mountain takes the shape of the biome at its foot, even where its summit is alpine. The
  knobs blend across the same border zone as the biome's colours and plants (no step in the ground, on CPU or
  GPU), and they are strongest in the heart of a biome. Biomes placed by the terrain itself (`marsh`,
  `sandy_beach`, `alpine` ...) cannot have shape knobs. Needs a body with a biome mix.
- **Mesas and buttes.** Above `cliffiness` 2 a second step (`Shape::field_extra`, `shape_extra` in
  `shaders/planet.wgsl`) raises flat-topped blocks from the open land: a 2 km noise lifts about half of the
  plains by a low 18 m step, and its higher parts by cliff-ringed tables 80 m and 140 m more. They keep off the
  shore and out of river cuts. The CPU and the GPU run the same code (the twin test covers it), so collision,
  `query_terrain` and `walkability` include them.
  The edge of canyon country goes up in four steps, moved in and out by bays and buttresses (64 m and 27 m). Only on
  ground over 80 m above the sea (whole from 160 m): low land, where towns stand, keeps a gentle edge.
- **Dunes and ergs.** A biome with `dunes` above 0 in `src/biomes.rs` (the hot desert: 1) gets dune seas (ergs)
  from the same step, weighted by how much of that biome's climate a place has, so they fade out across the biome
  border with no step. Ergs lie in regions of their own: a 65 km noise (`ergn`) picks them, so not every desert
  has dunes; the rest is stony plain and sand sheet (the biome's variants). The sand supply rises from an erg's
  margin, where the dunes thin out to lone crescents, to its heart. The wind of the region (two noises of 16 and
  32 km) picks the kind of big dune under them, blended over a few kilometres:
  - transverse ridges and crescents (one wind): crests across the wind, which blows from the equator to the pole,
    160 to 370 m apart, 5 to 35 m high, with a long gentle windward side, a sharp crest and a slip face at the angle
    of repose that faces the pole. Noises crowd and spread the crests (crowded dunes are lower, so the slip face
    keeps its angle), make each rise, fall and end (a low one has run ahead downwind, so its ends are horns), bend
    the line, and make neighbours merge and fork. Fields thin out to flats with lone crescents (barchans).
  - linear (seif) dunes (two winds): sharp, sinuous crests along the wind, one to four kilometres apart and 40 to
    110 m high, that rise and fall over kilometres and end or join their neighbours: the zero lines of a noise
    stretched eightfold along the polar axis (`wind_stretch`), bent by a finer one. One side of each crest is
    drawn in to under half the other's width, a steep slip face under the crest (which side changes from dune to dune).
  - star dunes (winds from all round): great mounds some four kilometres apart, up to 250 m high, with steep
    sharp arms (the zero lines of two 2 km noises, which cross, so arms meet in peaks) that wander out from the peak
    and join the next. Each arm is a ridge with a slip face, as the linear dunes have (one side drawn in to under
    half the other's width), and the arms carry the height down the mound's flanks, so a star dune is a peaked star
    of sharp crests rather than a dome. The terrain nodes an erg reaches allow for 250 m of dune.
  The transverse dunes cover the whole erg and ride the flanks of the linear and star megadunes (compound
  dunes), so the crests stay crisp close up and the big forms show from afar. Dunes stay off the shore and out of river cuts, and there are none within 5 km of the equator. Far grids fade
  each kind into its mean height once their cells are too coarse for it (the transverse ones from about 7 km, the
  big linear and star dunes much further, so they read from cruise height and orbit); collision always has the
  real thing. The terrain shader colours an erg by region (pale cream, golden or rusty orange-red over tens of
  kilometres, lighter and warmer than the stony desert round it, so a sand sea reads as one from orbit) and lays dark gravel or white salt pans (with the salt crust's polygons) on the flats between the
  dunes (`g_erg`, the `erg` varying). Where the mesh no longer holds the dunes (from about 2 to 6 km out) the ground
  draws their pattern itself with the same noises at the same places: the linear dunes' ridges, the star dunes' arms
  and the transverse crests while they cover a few pixels, crests light and slip faces and flats darker, and the
  flats a narrow share of the sand, so an erg has a grain from 30 to 300 km up (only in the pipelines with the
  dune code, `VOLC_CODE`). In a sand biome slopes stay sand (no scree, forest soil or rock below about 40
  degrees), slip faces are shaded a little deeper and no stones lie on sand slopes. `query_terrain` reports `erg`
  (share, kind, supply). The dune code is compiled with the volcanoes' (VOLC_CODE): the terrain nodes no erg can
  reach (`BodyData::erg_near`: no dune biome within a climate cell of their points, or the erg noise out of reach)
  take the pipelines without it, so the rest of the planet pays nothing for it. A biome-mix planet with a dune
  biome gets a neutral shape block by itself so that this step runs: it then pays the per-node shape lookup
  described under Cost. Planets without such a biome, and every single-biome planet, are untouched.
- **Karst and caves.** On a planet with the per-biome table, limestone country (the second weight of the rock map,
  `shape::limestone`, twin of `BodyData::rock_kind`) dissolves where the climate is wet and not frozen (`FieldQ::karst`,
  from moisture 0.3 to 0.5 and temperature 0.12 to 0.25), in regions of a 16 km noise and away from the shore and
  the river cuts:
  - dolines, smooth bowls 30 to 80 m across and a third as deep, in most 128 m cells (`karst_cell`, one feature per
    cell); one in eight is a collapse sinkhole with walls sheer from the rim, 14 to 26 m deep, and where the karst
    is warm that one is a cenote: its floor is flooded, drawn by the terrain shader as clear water, green-blue over
    the middle and near black under the walls, mirroring the sky at a low angle (shading only: it is not water to
    `is_water` or the swimmer). No plants grow on a cenote's floor (`arches::clear_tile`).
  - tower karst where it is warm and wet too (`FieldQ::tower`, temperature 0.62 to 0.78 and moisture 0.5 to 0.7), in
    groups by a 4 km noise: a tower in most 256 m cells, 80 to 150 m across and 70 to 220 m high, near-sheer sides
    under a domed top, frayed in plan by a 32 m noise, with a scree toe. Plants grow on their tops and toes; the walls
    show the limestone of the rock map.
  - cave mouths (`src/caves.rs`): placed rock like the arches, on their 1 km cells. A cell of limestone (more in
    karst, up to two in tower karst) or of canyon country (sandstone) may hold one, at a spot found from the height
    field by rule: level ground at the foot of a wall that rises 8 m within 14 m and 12 m within 16 m (tower feet,
    sinkhole and canyon walls, cliffs). A mouth is a buttress of rock 3.5 to 10 m wide set against the foot of the
    wall, standing out of it by about half its width, low at the front and flaring and rising behind into the wall,
    which swallows its back: an opening under an overhanging brow, lopsided (one shoulder higher and squarer, the
    top leaning over, a ragged rim; `caves::SKEW`), and a short passage behind it that darkens to black, in the four
    shapes of `caves::SHAPES`, drawn with the entities to 4 km. Its rock (entity.wgsl `cave_rock`, entity params.y
    below 0) is weathered grey limestone (or the canyon's sandstone) with no joints or beds drawn: lumps, solution
    pits, patches of fresher rock, dark water stains running down the faces and darker downwards from the brow, a wet
    dark soffit under the overhang, moss and algae at the foot and on the ledges by how wet the place is. The passage
    stays in front of the wall: a tower's wall is near sheer and the height field hides anything behind it.
    The walker is kept out of it by a sphere (nobody walks in yet). The cells are kept once found.
  The land round a showcase's or a home forest's home site keeps out of the karst (`Shape::karst_home`, to 14 to 17 km), so
  the spawn stays as it was. `query_terrain` reports `karst` (share, towers, the feature at the point: tower, cenote,
  sinkhole or doline, and the relief it adds) and, for queries of up to 16 points, `cave_mouths` within a kilometre
  (x, z, y of the sill's middle, facing in degrees from north, width, height, rock). The karst code is in terrain
  pipelines of its own (KARST_CODE, `Renderer::p_terrain_karst` and its shadow), the full pipeline with it, for the
  nodes karst can reach: `BodyData::karst_near` (a wet enough climate at their points, the rock-map and region noises
  in reach, away from the home site, a node under 2.5 km wide) sets bit 30 of the node's info (the bake slots are
  bits 17 to 29; test `bake_slots_fit_their_bits`). Every other pipeline, the full one included, has none of it: KARST_CODE is a const that only the karst modules switch on
  (`renderer::KARST_ON`); as an override left off it still cost about 1 ms of terrain at cruise. The pits and towers fade out by the camera's distance between 4.5 and 9 km (`karst_fade`,
  the same for the terrain, the trees and the water, so trees stay on the ground and far trees do no karst work);
  beyond, karst is level limestone ground. The budget did not allow more: a full-pipeline node costs far more
  than a lean one. Above 15 m the terrain is drawn in runs that keep the nodes' order (moving them cost early-z):
  the nodes that need the full pipeline (near a volcano, an erg or a delta) with it, those karst can reach with the
  karst one, and the rest with the one without the volcanoes; each shadow cascade is drawn the same way, karst nodes
  first (it was one pipeline for the whole frame, the full one as soon as one node needed it).
- **Shaped land changes the climate a little.** Lower mountains are warmer and throw less rain shadow, so biome
  borders move with `relief` and `mountain_height`.
- A new shape rebuilds terrain and vegetation like any recipe change: entities are not moved.
- **Cost.** `relief`, `ruggedness`, `mountain_height`, `valley_depth` and `valley_width` are free. `flatness`,
  `cliffiness`, `max_slope` and per-biome knobs need to know the climate and one noise at each place, which costs
  more than the terrain itself, so the renderer does not look them up per vertex: each terrain node gets them
  once, on 17 x 17 grid points (every second vertex), from a compute pass that runs when the node first appears
  (`shaders/shape_bake.wgsl`, `shape::BakeSlots`), and its terrain, shadow and water vertices read between those
  points and look the multipliers up from there. Grass looks its spot up once per tuft. On the cruise bench
  (High, 2560x1440, V100S) a planet with every biome and a per-biome rule takes 53.0 ms of GPU time a frame
  against 49.6 ms for the same planet without a shape (it was 90.6 ms when every vertex did the lookup).
  The CPU (collision, placement, `query_terrain`) keeps the exact field. Between grid points the drawn ground
  can differ from it; measured on 3,200 land points: by at most 1.2 cm on nodes up to 64 m across (everything within about 190 m of the
  camera), by 5 mm on average and 2.7 m at worst on 512 m nodes (1.5 to 3 km away), and by tens of metres at
  rare points of 4 km nodes (12 km and more away, where a grid cell is 128 m). The test
  `baked_multipliers_stay_close` measures this. The shaders with the shape code are a second set of pipelines
  (`SHAPE_CODE` in `shaders/planet.wgsl`), used only while a body needs them, so a system without such a body
  pays nothing.
- Away from the body the camera is on, the GPU draws per-biome overrides with the body's own values (the
  per-biome table is kept for one body). Collision and queries are right everywhere.

## Biome rules

The biome decides what grows on the terrain and how it is coloured.

| Field | Meaning |
| --- | --- |
| `vegetation` | `false` for a bare body: no trees, no ground cover, no grass |
| `forest_wavelength` | size of forest and meadow patches in metres |
| `forest_lo`, `forest_hi` | thresholds on the forest noise (0..1): below `lo` is open ground, above `hi` dense forest |
| `treeline` | `[start, end]` heights where the forest thins out and stops (default 520 to 700 m). Above it the ground turns to thin turf, scree and rock |
| `conifer_wavelength`, `conifer_line` | size of the broadleaf and conifer regions, and the `[start, end]` heights over which conifers take over |
| `snow_line` | `[start, end]` heights where snow appears (default 980 to 1130 m; it reaches lower in gullies and on the shaded side) |
| `polar` | metres added to the height near the poles when the lines above are evaluated, so high latitudes are colder |
| `tint_a`, `tint_b` | two rock and soil colours `[r, g, b]` that the ground shader mixes |

Forest density is also reduced on steep slopes, close to the water line and in natural clearings. The species
mix and placement rules are described in [VEGETATION.md](VEGETATION.md).

Beyond `tree_distance` the same density is drawn as the far canopy, a layer of the terrain raised by
`canopy_height`. It is built at three sizes: single crowns (cells of 6.4 m, smaller and pointed where conifers
stand, one in eight standing out above the rest), groups of crowns (26 m) and clusters of groups (100 m). Each is a
dome lit on the sun's side with a dark gap round it, in the shadow cast on the side away from the sun (longer when
the sun is low), and each crown and group has its own tone. A size is drawn while its cells cover more than about two
pixels (measured on the ground, so grazing views keep the groups) and fades to its own mean below that, so the wood
has the same tone at every distance and from orbit, and no ring shows where a size drops out.

## The biome library

A body can instead carry a mix of biomes from a library of 27 Earth biomes. The library is one table
(`src/biomes.rs`); `list_biomes` returns it with every field.

| Zonal (placed by climate) | Azonal (placed by the terrain) |
| --- | --- |
| `ice_sheet`, `tundra`, `taiga`, `montane_conifer_forest`, `temperate_broadleaf_forest`, `temperate_mixed_forest`, `temperate_rainforest`, `prairie`, `steppe`, `heath`, `mediterranean_scrub`, `savanna`, `tropical_dry_forest`, `tropical_rainforest`, `hot_desert`, `rocky_desert`, `semi_arid_shrubland`, `canyonlands` | `river_floodplain`, `marsh`, `bog`, `sandy_beach`, `mangrove`, `rocky_coast`, `salt_flat`, `alpine`, `lava_field` |

Short names work too: `forest`, `desert`, `tropical`, `jungle`, `grassland` and others (see `aliases` in `list_biomes`).

**Choosing.** `biomes` on a body is `"all"`, one name, a list of names, or weights:

    autbot call set_terrain '{"body":"Terra","seed":42,"biomes":{"forest":3,"tundra":1,"hot_desert":1,"tropical_rainforest":1,"prairie":1}}'
    autbot call set_terrain '{"body":"Terra","seed":7,"biomes":"all"}'
    autbot call set_terrain '{"body":"Terra","biomes":"hot_desert"}'
    autbot call set_terrain '{"body":"Terra","biomes":null}'

The same in the console: `planet new 42 forest:3 tundra:1 desert:1`. The planet is rebuilt in place, without a
restart; a new seed also chooses a new spawn site. `define_body` takes the same `biomes` field, and scenes save it
with the body. A body without `biomes` uses the single set of [biome rules](#biome-rules) above, as before.

**Placement.** Every point has a temperature and a moisture, and both follow the planet first and noise second:

- *Temperature* falls from the equator to the poles and with height (1 unit per 2,600 m). The poles are the ends
  of the body's spin axis, so the band where the sun stands overhead is the equator, in both hemispheres.
- *Moisture* follows the rain belts (wet at the equator, dry near 21 degrees, wet near 47, dry at the poles), one
  continent-sized noise, and the low ground by the sea.
- *Rain shadow.* The wind blows along the latitude: from the east in the tropics, from the west in the middle
  latitudes. Where the land upwind (about 3% of the radius away, 10 km on Terra) stands more than a few hundred
  metres higher than here, the air has lost its rain and the lee side is dry; slopes that face the wind are wetter.
- Noise from 32 km down to 400 m frays every border, so borders are ragged at every scale and never straight.

Each zonal biome has a climate envelope; a point gets the chosen biome whose envelope is nearest, so biomes that
were left out are replaced by their nearest neighbour. With weights, the borders are shifted until the land areas
follow the weights, but only inside the rules: a weight cannot move a biome more than about a quarter of the
temperature scale, so rainforest never reaches the poles. A single biome still covers the whole planet. `"all"`
keeps every biome in its natural climate. Azonal biomes are laid over the zonal ones where the terrain asks for
them: beaches and mangroves at the water line, marsh and bog on level ground just above the water table or in
level hollows where it rains nearly every day, alpine rock above 900 m, salt flats in dry basins, lava in patches.

**Climate rules of a planet.** Every body can have its own rules, saved with the body:

    autbot call set_terrain '{"body":"Terra","climate":{"tilt":35,"temperature":0.8,"contrast":1,"wetness":1.2}}'

| Field | Meaning |
| --- | --- |
| `tilt` | axial tilt in degrees, 0 to 90 (this is the body's `axial_tilt`, the same axis the sun and the day use). An upright planet has the steepest fall of temperature from equator to pole; the more it leans, the more summer sun the poles get and the weaker the fall. |
| `temperature` | 0 to 2, 1 = Earth-like. 0.8 is an ice-age world (ice from about 50 degrees), 1.3 a hothouse without ice. |
| `contrast` | 0 to 2, 1 = Earth-like: how much colder the poles are than the equator. 0 = the same everywhere. |
| `wetness` | 0 to 2, 1 = Earth-like: more or less rain everywhere. |
| `showcase_km` | 0 (the default) or 0.5 to 50. Shrinks the climate to this scale: temperature and moisture come from warped noise a few times this many km across instead of from latitude, and every chosen biome gets a fair share of the climate, so every biome is a short flight from anywhere, in flowing regions of mixed sizes. See *Showcase layout* below. |
| `home_forest` | `true` keeps the temperate broadleaf forest round the body's spawn (cooling at half the lapse up the hills), giving way to the planet's own climate 7 to 29 km out. For a climate by latitude (`showcase_km` 0); the default world's Terra has it. Default `false`. |

In the console: `planet climate` shows the rules of the planet you are on and the latitudes of its bands,
`planet climate tilt:35 temp:0.8 wet:1.2` changes them, and `planet new 42 all tilt:10 temp:1.2` makes a new
planet with them. `get_body` returns the rules as `climate` and what follows from them as `climate_in_effect`
(the latitude where the tropics end and where temperate, boreal, tundra and ice begin). `define_body` takes the
same `climate` object (without `tilt`: use `axial_tilt`). Biomes do not move with the seasons.

**Showcase layout: every biome in reach.** `climate.showcase_km` shrinks the climate so every biome is near, instead of
latitude bands, for looking at all of them, testing, or a game that wants an even mix:

    autbot call set_terrain '{"body":"Terra","seed":244,"biomes":"all","climate":{"showcase_km":2.5}}'
    planet new 244 all showcase:2.5                      (console)

Temperature and moisture are no longer set by latitude but by two warped noise fields, about 6 and 4.5 times
`showcase_km` across, and temperature still falls with height (from the hottest to the coldest biome over 1.6 km of climb), so
cold biomes climb the hills and wet ones gather in the lowlands. The climate table is then shared out so every
chosen biome gets a fair part of the land (the test `showcase_gives_every_biome_a_fair_share` checks that none
falls far below the mean). The result has no straight lines or repeats: regions are blobs and fingers of
different sizes that follow the land, from a few hundred metres to several km. The azonal biomes (shores, marsh,
lava fields...) keep their own terrain rules. With seed 244 all 27 biomes are within about 5 km of the spawn
point `SHOWCASE_SPAWN` in `src/biomes.rs` (latitude -5.221, longitude -142.5125); another seed needs its own spawn
(the ignored test `showcase_spawns` searches for one).

**The start world** (`scenes/showcase.json`) puts the showcase on a simulated planet ([PLANETS.md](PLANETS.md)): preset
`simulated`, seed 3, spawn 4.1194, -35.1747. The land is the planet's own, with its rivers, coast and ranges; the showcase
climate decides what grows round the start, a little wetter along the rivers, and beyond it the climate the simulation
worked out from its winds and rain takes over across the same border. The test `start_world_has_everything_near` holds
all 27 biomes within 8 km, mountains, the sea and a river near, and dry, level ground under each of the seven towns.
To look for such a place on another planet: `SEED=42 cargo test --release start_places -- --ignored --nocapture`
lists the best ones (biomes in reach, level ground, coast, river, peaks), and `start_land` writes the land round one
as numbers for choosing town sites.

**The showcase keeps to the land round the spawn.** A body with a spawn (every body once the engine has picked
one) holds the showcase climate only near it: within at least 7 km of the spawn
everything is exactly as above. From there the border runs in lobes and bays that follow the showcase's own
regions (between about 7 and 17 km out), and over the next 12 km the planet's own climate takes over (the
temperature first, so no ice or snow of a cold showcase region is left in a hot land), so from
the air and from orbit the planet looks like Earth and not like a patchwork:

| Latitude (sea level) | Climate beyond the showcase |
| --- | --- |
| 0 to about 17 | a mosaic: rainforest cores, tropical dry forest and savanna between them (green and tan by season) |
| about 17 to 35 | the desert belts: hot and rocky desert, semi-arid shrubland, savanna and Mediterranean scrub at the wetter edges |
| about 35 to 60 | temperate forest, prairie and steppe in the drier interiors |
| about 60 to 70 | taiga and tundra |
| above about 72 | ice sheet |

This is its own climate (`far_tm` in `src/biomes.rs`, twin in `shaders/planet.wgsl`), drawn after Earth's: the
bands follow the angle of latitude, the rain belts are wet at the equator and near 50 degrees and dry near 25 and
at the poles, uplands are drier than the coast (the interiors of continents; the lowlands below 300 m are a
little wetter), the rain shadow and windward slopes work as in the planet climate above, the temperature falls 1
unit per 5,500 m of height and 0.22 more between 1,800 and 2,800 m (so snow and alpine rock crown only the highest
ranges, along their crests, and not every hill over a kilometre), and where it is coldest the land lies under ice.
The wet tropics are a mosaic, not one rainforest: where the 32 km noise and the drier side of the continent noise
say so, the wettest climates are pulled down into dry forest and savanna (never as far as desert), so about 40% of
the land within 15 degrees of the equator is rainforest, a third dry forest and a sixth savanna. The noises behind it are
continent-sized (128 and 192 km on Terra, and one of 32 km), with nothing finer, so regions flow over hundreds of
km with frayed borders instead of breaking into patches with every hill. It reads the showcase's own biome table (the table is the same
everywhere, so nothing near the spawn moves); where that table gives a cell another biome than the planet's own
table would (alpine rock in the boreal cells, for example), the climate is moved to the nearest cell of the right
biome (`Climate::far_remap`, at most 8 cells, the ones with the most land first). Dry land is hotter, so the desert
belts are mostly sand seas, beige from orbit, with red rocky desert in parts. There are no lava fields out there,
and salt pans only in a few dry basins (the local noise is lowered, `FAR_LOCAL`). A body without a spawn (built
directly, as in tests) keeps the showcase everywhere.

**A noise planet for the showcase** (preset `showcase`, the start world's until December 2026; `scenes/flora_test.json` uses it) is `earthlike` with more
sea: the continents come in later and the sea floor lies deeper (`continents` from 0.20 noise units higher, 1,100
m instead of 520), so about 30% of the planet is land, in a few large continents with shelves round them instead
of a scatter of islands, and the mountains of the sea bed stay under water. The basins of the land that lie below
the sea's level (each would be a lake) fill up to a plain 12 m above it, except in lake districts some tens of km
across (the `lakes` layer, a blend whose band is upside down: it takes hold below 20 m above the sea). Its remap
band is narrow, so a basin is filled all the way or not at all: a half-filled one is a sheet of water a few
metres deep, and the coarse far grid drew those as blue-grey squares over the land. The spawn
lies well inside a continent and in a lake district, so within 5 km of it the land is earthlike's to the metre
(the test `showcase_terrain_keeps_the_spawn`).

From high up the shallow shelves of warm seas show their turquoise down to some 100 m of depth (near by, the
colour fades within about 25 m). Fair-weather cumulus come in fields about 130 km across with clear sky between
them (`cloud_region` in `shaders/lighting.wgsl`), so from orbit they are patches of speckle, not an even sprinkle.

**From far off.** Far terrain is a coarse grid, and the climate and the woods are worked out at its corners. Read
straight from those, every border between biomes would run along the grid's straight edges. The terrain's pixel
shader bends them: one fbm (65 km down to 2 km, finer octaves fading with distance) nudges the climate and the
tree cover of every pixel beyond 8 km, the blend between neighbouring biomes widens with distance (from 12 km out), and regional
variants fade out, so borders seen from the air and from orbit are ragged and soft. The field that places woods and open ground (`forest_density_f`) loses its finer
octaves on the far grid, and one or two octaves of value noise cut by a steep threshold drew blocky patches with
stepped edges; beyond 20 km each pixel where the tree cover is changing works the field out with the octaves its
own size allows and moves the cover by the difference from the grid's corners, so the patches have round edges. Rivers are drawn from the grid's corners
only within some 150 to 300 km: further out a corner on a river spread its level over cells kilometres across,
squares of water on the land. Marsh pools from kilometres up are scattered and dark. Beyond about 80 km the share
of conifers is read per pixel from the biome instead of from the grid's corners, where a corner with more conifers
than its neighbours drew a faint darker, bluer square round it. Coasts and
lake shores are where the coarse grid crosses the sea's sphere, a chain of straight segments; from 12 km out a strip
of the lowest land along that line, from 0.3 to 1 times 1/300 of the distance wide and wandering with a noise
(`coast_pull`), is drawn as a dark, wet edge of the water (the same for sea and lake: no turquoise rim round lakes), so shores are ragged (not where the land is nearly flat, where it would flood
whole plains). In the seasonal tropics (savanna, the dry woods; not the showcase) the grass goes to straw and the woods
brown in the dry half of the year, which is the local winter, so the belt is green on one side of the equator and
tan on the other and swaps with the seasons (`settings::season_place`; the equator itself has rain all year).
Away from the tropics the seasons follow the hemisphere, and in winter snow lies where the climate is cold enough: boreal and colder country, and high ground. The cool temperate woods get at most a light dusting, and warm or dry country (deserts, canyonlands, steppe) none; the winter snow line comes down the mountains only where the place itself is cold. The ground's own data (`query_terrain`, plants) is unchanged by this.

**Variants inside a biome.** One biome is not one look. Inside every biome the seed lays out regions some 400 m
to 1.5 km across with soft, irregular borders, and each is one of the biome's variants:

| Variant | Forests | Grasslands | Hot desert | Tundra, heath, bog, marsh, alpine |
| --- | --- | --- | --- | --- |
| `lush` | closed young forest, thicket, more undergrowth | tall grass and flowers | cactus and shrub country with scattered acacias and palms | shrub tundra, tall heather, wooded bog, willow carr, alpine meadow |
| `sparse` | open woodland, grass between the trees | short grass with bare soil and stones | stone pavement (reg) with a few cacti | fellfield, grass moor, pool complex, open water, scree |
| `other` | meadow country with groves | groves and shrubs | the dune sea: bare sand, no plants at all | wet sedge with pools, wet peat, sphagnum lawn, mudflat, bare slabs |
| `old` (plants only) | old growth: few big trees, little under them | | | |

About a fifth of the land goes to each of `lush`, `sparse` and `other`; a quarter stays the plain biome. The
ground agrees with the plants: the variants change the same values the terrain and the grass read (grass cover
and height, tree cover, scrub, sand, stones, bare rock, pools, wetness), so a dune sea is bare sand on the ground
too. Snow and the conifer share stay the biome's own; the colours shift a little so the regions read from
the air (lush greener and darker, sparse paler, old stands darker, stone pavement darker gravel). Each variant is a `Pole` in the biome's row in
`src/biomes.rs` (`lush`, `sparse`, `other`, `old`): numbers added to the row's ground values, multipliers for the
closeness of the woods, the undergrowth, the loose stones and the tree size, lone plants added, and species
favoured or held back. A row that names none gets mild ones derived from its own values (`auto_pole`), so a new
biome has variants from the start. `list_biomes` shows them per biome under `variants`. The flora dial
`variation` scales all of it: `set_terrain {body, flora: {variation: 0}}` gives one look per biome again,
`{biomes: {hot_desert: {variation: 0}}}` does so for one biome (console: `planet flora variation:0`).
Where the regions lie follows two slow fields the climate already works out (`Climate::variant`, twin
`variant_weights` in `planet.wgsl`); the table the shaders read is the `BiomeVary` uniform block. The shader
takes the variants of the nearest table cell only (reading four cost the terrain pass 0.6 ms), so they fade out
in the middle of the band where two biomes blend.

Inside a region the plants are not even either (`src/forest.rs`, `grain_at` and `lie_of_land`, both scaled by the
same dial): a field with features 50 to 100 m across makes groves, clearings and clusters, and the ground decides
the rest. Hollows (ground lower than its surroundings 40 m away, `hollow_at`), river banks and lake shores carry
more trees, shrubs and undergrowth, ridges and steep slopes fewer; in dry biomes the effect is three times as
strong, so a desert's trees and shrubs stand in its washes. Large boulders (`big_prop_at`) follow the variant's
`rocks` multiplier like the loose stones: none in a dune sea, many on stone pavement. Below a cliff (ground 10 to
16 m higher 18 m away, `under_cliff`) there are block fields: more boulders, bigger, each with one to three smaller
blocks lying round it. Stones and boulders take the habit of the region's rock: each tile's record (`tile_climate`,
TileAux a.w and b.w) carries the four rock weights of `rock_kind`, each stone draws its rock from them by its own
seed, and the vertex shader (`rock_shape` in veg.wgsl) pulls the jointed boulder mesh towards a rounded woolsack
(granite), a squared block (limestone), a flat slab (sandstone) or a broken six-sided column lying on a face
(basalt), keeping some of its own lumps. Their colour was already the region's rock (TileAux b.rgb). A flatter
shape keeps its top where the boulder's was (0.46 r above the centre), so a stone set deep reaches less deep rather
than sinking out of sight. A block-field boulder too big for the trees round it falls back to the ordinary size.

**Flora dials: plants outside the usual.** A body can carry a `flora` block (saved with the body and in scenes,
like `climate`) that makes its plants bigger, smaller, denser or of other kinds than the biomes say. Everything
defaults to 1, and a body without the block is generated exactly as before.

    autbot call set_terrain '{"body":"Terra","flora":"jurassic"}'
    autbot call set_terrain '{"body":"Terra","flora":{"tree_scale":2,"species":{"tree_fern":5,"oak":0},"biomes":{"savanna":{"tree_density":0.3}}}}'

| Dial | Range | Meaning |
| --- | --- | --- |
| `tree_scale` | 0.2 to 6 | size of trees and tall plants. Collision, shadows, impostors, LOD distances and culling follow it. An instance can be at most 4 times its model, so a tree that is already large stops growing there. |
| `tree_density` | 0 to 4 | how many trees stand per area (a closed forest cannot get much denser than it is) |
| `size_variance` | 0 to 3 | spread between small and veteran trees; 0 = all one size |
| `undergrowth_scale`, `undergrowth_density` | 0.2 to 6, 0 to 5 | ferns, bushes, saplings, herbs, flowers, tall grass tufts, heather, dwarf shrubs, sagebrush and bunch grass (`sagebrush`, `bunchgrass` in a biome list or `species`) |
| `grass_height` | 0.2 to 3 | height of the grass blades |
| `rock_scale`, `rock_density` | 0.2 to 6, 0 to 5 | loose stones (and the size of boulders) |
| `variation` | 0 to 2 | how different the regions inside one biome are (see "Variants inside a biome" below): 0 = every biome looks the same all over, 1 = as the library says |
| `species` | 0 to 20 per name | `{"tree_fern": 5, "oak": 0}`: 0 removes a plant, more than 1 favours it, and a favoured tree also joins woods whose biome does not list it. Names: the trees of `list_biomes` and the undergrowth kinds. |
| `biomes` | | the same dials for one biome by name; a dial given there replaces the body's value in that biome |
| `fauna_scale` | 0 to 10 | how many animals there are (insects, fish, birds, deer and the herds of every biome, wolves and big cats): 0 = none. For the body only, not per biome. See "Animals" below. |

Presets (one table, `FLORA_PRESETS` in `src/biomes.rs`): `earth`, `jurassic` (trees and ferns twice the size; tree
ferns, conifers and palms favoured; no flowers), `carboniferous` (giant ferns, tree ferns and cane thickets),
`ice_age` (stunted, sparse, cold species), `miniature` (0.4 of the size, also `bonsai`), `overgrown` (denser).
A preset can be combined with dials of your own: `{"preset": "jurassic", "tree_scale": 3}`.

In the console: `planet flora` shows the values in effect, `planet flora jurassic`, `planet flora tree_scale:2
savanna.tree_density:0.3 fern:3`, `planet flora off`, and `planet new 42 all flora:jurassic`. `get_body` returns
the block as `flora` and every value in effect as `flora_in_effect`; `list_biomes` lists dials and presets.

**Forests change with latitude inside one biome.** The share of conifers rises towards the cold, and the species
follow the temperature: the cold end of any forest is spruce, pine and birch, the middle oak, beech and maple.
Each biome lists its own species (`vegetation` in `list_biomes`); the tropical, dry and wetland species in those
lists appear as soon as the tree catalogue has them, and are skipped until then.

**What a biome sets.** Grass colour, cover and height; the colour of bare ground and whether it is sand; loose
stones; rock pavement and rock colour; snow; wetness; pools of standing water (marsh, bog, tidal mud, thaw ponds);
aridity (no moss on stones, sun-cracked mud, a salt crust in polygons, cured straw instead of green blades); low
woody cover such as heather, sage and maquis with its own colour; forest density and the share of conifers; and
a list of plants by name with weights. That list also covers the undergrowth and the litter (`fern`, `bush`,
`sapling`, `tallgrass`, `flower`, `herb`, `mushroom`, `leaflitter`, `twigs`, `cones`, `mosspad`, `pebbles`): a
biome that does not list a kind has none of it. A name the engine does not have is skipped. `query_terrain` and
the script function `biome(x, z)` return the biome's name.

### Animals

![Elk, deer, gazelles, wildebeest, bison, caribou, mountain goats and a zebra, all sculpted in code](images/wildlife_kinds.jpg)

Small animals are placed by rule like plants and streamed with the vegetation tiles (`src/fauna.rs`); they are
decoration only. `flora.fauna_scale` multiplies their numbers (0 = none).

| Animal | Where | When | Seen to (preset `high`) |
|---|---|---|---|
| butterflies | warm, green, open ground and glades, most in flower patches; more in the lush variant of a biome, fewer in the sparse one | by day, not in rain, not from late autumn to the end of winter, not on snow | 28 m |
| dragonflies | the water's edge in warm country | as butterflies | 32 m |
| ground birds (flocks of 4 to 9) | level open ground with thin grass or scrub, not too cold | by day; fewer in rain, gone on snow | 110 m |
| fireflies (2 to 8 per spot) | warm, humid meadows and wood edges | at dusk and at night in summer; they drift low and blink | 45 m |
| fish (shoals of 4 to 12) | clear water 0.4 to 2.5 m deep near shores, not pools or marsh | not under ice | 30 m |
| ducks (groups of 2 to 8) | calm water 0.3 to 5 m deep near the level of the sea: lakes, lowland rivers, sheltered bays and lagoons (land in six of eight directions within 200 m); not the open sea | most leave in winter, all when the land is snowed in | 320 m |
| herons and egrets | the shore line and ankle-deep water in warm country | most leave in winter | 380 m |
| deer (groups of 2 to 6) | in and at the edge of woods, not dense forest or wetland: deer in temperate woods, red deer / elk in montane forest and taiga (caribou in a third of the taiga's groups), small spike-antlered deer in tropical forest and mangrove | always | 660 m |
| savanna herds (10 to 40, one kind to a herd) | open grassland in savanna and tropical dry forest: gazelles (two herds in five), zebras (two in five), wildebeest (one in five); gazelles alone in dry shrubland | always | 660 m |
| bison (herds of 10 to 40) | open grassland in prairie and steppe | always | 660 m |
| caribou (10 to 40) and musk-oxen (6 to 17) | open tundra, about two caribou herds to one of musk-oxen | always | 660 m |
| wild asses (3 to 8) | open hot and rocky desert and canyon country, fewest on sand | always | 660 m |
| mountain goats (2 to 6) | steep slopes (about 20 to 60 degrees) around and above the tree line, or in mountain and moor country (alpine, montane forest, taiga, tundra, heath), below the snow, not in hot country | always | 660 m |
| wolves (packs of 3 to 6) | lying up 40 to 100 m from a herd of the temperate woods, taiga, tundra, steppe or prairie (three herds in ten on open country, one deer group in twelve) | always | 660 m |
| big cats (1 to 3) | lying up near four savanna or dry-shrubland herds in ten | always | 660 m |
| falling leaves (12 per tree, not animals) | under every deciduous broadleaf tree (oak, beech, maple, birch, willow, larch), never under conifers or evergreens; each in its own tree's autumn colour | a few yellowed ones in summer, many while the trees turn and shed, more in a gust and in strong wind; none from when the trees are bare until the next summer | 24 m |
| motes: pollen, seed fluff, dust (not animals) | wherever plants grow, most over dry open grassland | by day, not in rain or on snow, more in wind and in a gust; bright where the sun catches them, barely there in shade | 12 m |

None live above the tree line, on bodies without vegetation or inside the cleared ground of a settlement. All
motion (flight paths, wing beats, pecking, drifting, grazing, walking, darting) is computed in the vertex shader
from the time, the camera position and the animal's own seed, so nothing is simulated and animals cost nothing
where none are in view. Animals react to the player: ground birds fly off within a few metres; ducks paddle away
or flush; deer and antelope look up, then bound off with the tail raised; bison only move off when very close;
fish dart away. Butterflies, dragonflies and fireflies do not mind. Birds, ducks and fish go by how near the
player is. The large animals run a timed flight of their own (`gz_flight` in veg.wgsl), so they move at their own
pace however fast the player comes on: when the player's path comes within the animal's reach (`gz_wary`) it is
startled, freezes for a moment with its head up (0.25 to 0.85 s, bison up to 2 s, each animal its own, so a herd
breaks up in a ripple rather than as one), wheels round in about half a second, gathers speed to its kind's top
speed and pulls up a fair way off (`gz_speed`: deer 6 m/s² to 11 m/s over 30 m, gazelles to 14 m/s, bison only a
4.5 m/s trot over 10 m, wolves and big cats to 12 m/s over 60 m); its legs go from a walk to a bound with its
real speed. It runs along one of four fixed directions of its herd's, the one pointing most away from where the
player came in, so circling it does not swing it round. It stays off (deer and hunters slipping out of sight into
cover) while the player is within a wider reach (1.5 times plus 10 m, so it does not flicker at the edge),
puts its head down to graze again once calm, and 30 to 70 s after the player has gone it turns and walks back at
0.8 m/s; startled again on the way, it stops, wheels and runs on from where it is. Nothing is simulated: the
flight is worked out afresh every frame from the renderer's record of the player's path on foot (`Globals::scare`:
up to 62 places 10 m apart, the player's place now, and a sphere round them so animals away from all of it skip the
work), taken as straight steps between them, with the times the player crossed each animal's reach found exactly
along them. Places near the player are kept however old (others go after 150 s once 150 m behind), so an animal
never forgets it was startled and snaps home in view. Hunters keep the widest distance of all (they slip away from
55 m). Hunts: a pack or a pride and the herd it lies up by carry the same hunt bits (`fauna::hunt_bits`: where the
hunters lie from the herd's middle), from which the shader times a cycle of 2.5 to 4 minutes (`gz_hunt`): the
hunters stand and look about, creep half way in, low, and in three cycles in five dash on through the herd's place,
then walk back; the herd looks up during the stalk and bolts 45 m away from them at the dash, drifting back as they
leave. One chase in five ends in a kill (`gz_kill`): the herd's straggler (the animal placed at its middle, marked in
the lowest bit of its position's x, `fauna::prey`) bolts with the herd but is run down a little past the middle, goes
down on its side and lies there while the hunters crouch over it, heads down; near the end of the cycle they walk back
and it fades, the herd keeping off until they have gone, and it fades in again in the herd as the next cycle starts. No blood or wounds. The shader has no terrain, so it moves them in a straight climb: each carries the rise of its way (`fauna::hunted`,
in the yaw bits a large animal does not use), and the side the hunters lie up on is the one of eight round the herd
whose ground keeps within 1 m of such a line (`HUNT_LINE_BUMP`; a herd with none has no hunters). The large animals wander slowly between
feeding spots.

**How the large animals are made** (`src/beasts.rs`). Thirteen kinds, each from a table of its own (`Plan`): where
every joint of the skeleton is, taken from the animal's real proportions, and how thick the flesh is along it. The
body is sculpted once at start-up as a distance field (lofts for trunk, neck and head, capsules and muscles for the
legs, blended where they meet), turned into a mesh by surface nets and reduced to four levels (about 14,000, 3,200,
900 and 260 triangles); horns, antlers and eyes are added as meshes. Each vertex knows its two bones, what it is
made of (hair, horn, hoof, nose, eye) and how long its hair is. Seven shells of fur ride on the nearest level only.
`renderer.rs` files each kind under a draw list of its own (64 + the kind), so an animal is one instanced draw per level.

**How they move** (`bz_*` in veg.wgsl). The vertex shader poses 26 bones afresh each frame from what the animal is
doing (`Doing`, filled by `gz_moving`): walk, trot (or pace) and gallop with the footfall order and stride length of
each kind, grazing, looking round, creeping, lying up and, for gazelles, stotting. A foot on the ground stays where
it was set down: the phase of the stride comes from the distance walked, not from the clock, and the leg is solved
from the hip to that foot (two-bone IK). The slope of the ground under the animal rides in spare low bits of its
position (`fauna::sloped`), so feet, belly and path follow the hillside. An animal that runs from the player or from a
hunt goes by a map of the ground round the camera instead (240 m across, a height every 1.25 m, `herd_ground` in
grass.wgsl, made anew as the camera moves), so it treads the humps and hollows it crosses.

**Rest.** Herds lie up and get up together in bouts of about seven minutes (`gz_rest`): most at midday and in the
night, few at dawn and dusk, when they feed. A startled herd is on its feet before it runs. Young have larger heads
for their size, and no horns or antlers worth the name.

**Coat.** `beast_material` draws strands in the shells close by, a grain along the lie of the hair further off,
wet eyes with iris and pupil, horn and hoof. A
zebra's stripes are a phase stored per vertex and drawn per pixel, so they stay sharp at any distance. Four stags in
ten carry antlers, cast in late winter and grown again over the summer. The kind of a large animal is in instance bits
15-18 and its hunt in bits 19-25. `census` counts them by kind. To find them for a picture: `cargo test --release fauna_map --
--ignored --nocapture` (with `SEED=244 SHOWCASE=2.5` for the showcase world) prints places and ready camera
positions (see the test in `src/forest.rs`).

## The built-in presets

| Preset | Layers | Water | Vegetation | Used by |
| --- | --- | --- | --- | --- |
| `earthlike` | continents, continental, highlands (mask), mountain_mask (mask), mountains, hills, mid, detail, rivers (river), alpine, crags | sea at 40 m | yes | Terra (the default world adds more sea, see below), and scenes saved without a universe |
| `showcase` | as `earthlike`, deeper and wider sea, and lakes (blend) | sea at 40 m | yes | Terra in `scenes/flora_test.json` |
| `simulated` | land, rivers, relief and climate from a simulation of plates, rain and erosion, with noise only for what is smaller than a cell ([PLANETS.md](PLANETS.md)) | sea, rivers and lakes from the simulation | yes | Terra in `scenes/genesis.json` |
| `archipelago` | islands (mask), seabed, peaks, hills, detail | sea at 40 m | yes | |
| `desert` | basins, mesa_mask (mask), mesas, dunes, canyons, detail | none | no | Rust |
| `ice` | plates, ridges, cracks, detail | none | no | |
| `moon` | maria, big_craters, craters, rubble, detail | none | no | Selene |

Terra's `earthlike` recipe, as an example of real numbers: `continents` is fbm with a 208 km wavelength and
520 m amplitude; `mountains` is erosion noise at 2.6 km with 1,250 m amplitude and power 1.7, multiplied by the
two masks; `rivers` is a `river` layer at 7 km with water 22 m wide at the coast. The base is 95 m.

### The default world

The world a game starts in without a scene (`Universe::new_world`) is not the plain `earthlike` forest planet any
more. Terra there has every biome of the library placed by its own climate (`biomes: "all"`): rainforest and
savanna round the equator, beige desert belts, temperate land, taiga, tundra and ice caps, as on the showcase planet
beyond its patchwork. Its continents come in later over a deeper sea bed (about 20 to 43% land instead of 40 to
60%), by the showcase's shift or less, as far as the land within 8 km of the spawn stays exactly as it was. The
spawn is the site the forest planet would choose, and round it the climate is held to the temperate broadleaf
forest (`climate.home_forest`, cooling at half the usual rate up the hills so the conifers come in from about 320
to 650 m, as on the forest planet); the planet's own climate takes over 7 to 29 km out, on the same border as a
showcase. So the spawn is the same walkable forest by the same lake, and from orbit the planet has climate bands,
continents and oceans. The body's definition carries all of this (`get_body` shows the recipe, `biomes`, `climate`
and `spawn`); changing the seed fits the seas and the spawn again.

Scenes saved without a `universe` key (such as `scenes/vertical_slice.json`) still get the plain forest planet
(`Universe::default_system`), so they look as they always did.

`procgen_presets` returns every preset in full, scaled for a body radius (large layers are sized relative to
the body). It is the best starting point for your own recipe:

    autbot call procgen_presets '{"radius":150000}'

## Tools

| Tool | Use |
| --- | --- |
| `procgen_presets {radius?}` | the presets with full recipes and biomes, plus the lists of noise kinds, remaps and ops |
| `get_body {body}` | the recipe and biome a body is using now |
| `set_terrain {body, preset}` | switch a body to a preset (clears a custom recipe) |
| `set_terrain {body, terrain, biome, seed}` | give a body a custom recipe and/or biome; `null` removes it again |
| `set_terrain {body, seed, biomes}` | a new planet from a seed and a biome mix, see [The biome library](#the-biome-library) |
| `set_terrain {body, shape}` | how drastic or level the land is: a preset or knobs, see [Terrain shape](#terrain-shape) |
| `list_biomes` | every biome in the library with its climate, ground and species |
| `define_body {...}` | add a body with a preset or recipe, see [UNIVERSE.md](UNIVERSE.md#tools) |
| `sample_noise {noise, wavelength, octaves, seed, points}` | evaluate one noise function at `[x, z]` points, to preview a layer |
| `query_terrain` | height, slope, forest density, biome and `underwater` at points (`points: [[x,z]]` or `latlon: [[lat,lon]]`) |
| `find_sites` | flat, dry, open places for building |
| `scatter` | place many entities by rule |

Quick experiments on the home planet:

    autbot call set_terrain '{"body":"Terra","preset":"archipelago"}'
    autbot call set_terrain '{"body":"Terra","seed":7}'
    autbot call set_terrain '{"body":"Terra","preset":"earthlike","seed":1337}'

The last line goes back to the plain `earthlike` recipe (the default world's Terra also has more sea and its
climate: see The default world above).

In the console, `seed 7` changes the world seed and `set planet_radius 600000` the size of the home planet.

## Scatter rules

`scatter` places copies of a mesh inside a circle, at points that pass a rule. The same placement is available
in scripts as `scatter(mesh, count, x, z, radius, seed)`.

    autbot call scatter '{"mesh":"tree:boulder","count":30,"x":120,"z":-40,"radius":60,"seed":3,
      "rule":{"max_slope_deg":20,"spacing":6,"scale":[0.6,1.8]},"entity":{"tags":["rocks"]}}'

| Rule field | Meaning |
| --- | --- |
| `min_height`, `max_height` | allowed ground height in metres |
| `max_slope_deg` | steepest allowed ground |
| `min_forest`, `max_forest` | allowed forest density (0..1), for example `max_forest: 0.1` for open meadow only |
| `spacing` | minimum distance between items in metres |
| `allow_water` | `true` to also place under water |
| `noise_wavelength`, `noise_threshold` | clumping: only place where a noise of this size is above the threshold |
| `scale` | `[min, max]` random size |
| `align` | `up` (upright) or `normal` (tilted with the ground) |
| `random_yaw` | random rotation about the vertical axis |

Without `mesh`, or with `dry_run: true`, `scatter` only returns the points. The result reports `requested` and
`placed`; fewer are placed when the rule rejects too many candidates.

## Worked example: the planet Aqua

`examples/define_planet.ps1` adds an ocean planet with island chains and a small moon. It was run against this
build; the numbers below are its real output. Start an engine (`autbot.exe headless` is enough) and run:

    powershell -ExecutionPolicy Bypass -File examples\define_planet.ps1

### 1. The recipe

    {
      "base": -120,
      "sea_level": 0,
      "layers": [
        { "name": "shelf",       "noise": "fbm",     "wavelength": 60000, "octaves": 4, "seed": 7,  "amplitude": 260 },
        { "name": "island_mask", "noise": "fbm",     "wavelength": 18000, "octaves": 3, "seed": 11,
          "op": "mask", "remap": "smoothstep", "lo": 0.0, "hi": 0.45 },
        { "name": "peaks",       "noise": "ridged",  "wavelength": 5000,  "octaves": 6, "seed": 23, "amplitude": 550,
          "mask": "island_mask" },
        { "name": "hills",       "noise": "erosion", "wavelength": 600,   "octaves": 5, "seed": 31, "amplitude": 35 },
        { "name": "detail",      "noise": "fbm",     "wavelength": 40,    "octaves": 3, "seed": 41, "amplitude": 1.0 }
      ]
    }

How to read it: the base is 120 m below sea level, and `shelf` adds broad swells of up to 260 m, so most of the
planet stays under water. `island_mask` adds nothing itself; it is 0 over most of the planet and rises to 1 in
patches about 18 km across. `peaks` are sharp ridges up to 550 m high, but only where the mask allows. `hills`
and `detail` give the ground its small-scale shape everywhere.

### 2. The planet and its moon

    autbot call define_body '{
      "name": "Aqua", "kind": "planet", "parent": "Helion",
      "radius": 150000, "surface_gravity": 6.0,
      "orbit": { "semi_major_axis": 2.0e10, "mean_anomaly": 300 },
      "preset": "archipelago", "terrain": { ...the recipe above... },
      "atmosphere": 1.0, "seed": 99, "spawn": [10, 20]
    }'
    autbot call define_body '{
      "name": "Pebble", "kind": "moon", "parent": "Aqua",
      "radius": 20000, "surface_gravity": 0.8,
      "orbit": { "semi_major_axis": 1200000, "inclination": 10 },
      "preset": "moon", "atmosphere": 0, "seed": 5
    }'

`preset: "archipelago"` supplies the biome rules (forest, tree line, snow); the `terrain` recipe replaces that
preset's terrain. `spawn` puts the origin of Aqua's site frame at latitude 10, longitude 20.

### 3. Check it

The script samples the planet on a grid of latitudes and longitudes with `query_terrain` and prints:

    defined Aqua: radius 150 km, gravity 6 m/s2, sea level 0 m
    survey: 945 points, 42 % land, highest 838 m

That is more land than intended for an ocean world; lowering `base` or the `shelf` amplitude would shrink the
islands. This is the normal loop: change a number, call `define_body` or `set_terrain` again, survey or take a
picture, repeat. A view of the whole globe:

    autbot call screenshot '{"body":"Aqua","lat":10,"lon":20,"alt":450000,"pitch":-89,"time_of_day":12,"path":"aqua.png"}'

### 4. Use it

The script then moves the player there (`command {"line": "goto Aqua"}`), asks `find_sites` for flat dry
ground within 20 km, scatters 30 boulders around that site by rule, and saves everything to
`examples/aqua_planet.json`. The scene's `universe` block contains Aqua and Pebble, so loading the scene brings
the planet back:

    autbot.exe --scene examples\aqua_planet.json

Try `orbit`, `goto Pebble` and `goto Terra` in the console.

## Terrain edits

Recipes shape whole planets. For one building site use terrain edits, which are stored in the scene and applied
on top of the recipe on both CPU and GPU:

    autbot call edit_terrain '{"kind":"flatten","x":1484,"z":2825,"radius":42,"falloff":18}'

`flatten` levels a disc (to `height`, or to the height at its centre) and clears vegetation; `raise` adds or
removes height; `clear` only removes vegetation. `undo_terrain` removes the latest edit. A scene can hold up to
262,144 edits. They are kept in a spatial hash grid (64 m cells for small edits, 1024 m and 16 km cells for big and huge
ones) on both the CPU and the GPU, so a height query only visits the edits that can reach it:
a city's thousands of plot and road edits cost about what a few cost. Adding edits one at a time (a `batch` of
thousands of `edit_terrain` calls) is cheap too. See [TERRAIN_EDITS.md](TERRAIN_EDITS.md) and [AGENT_API.md](AGENT_API.md).

## Things to know

- Changing a recipe, a seed or the radius rebuilds terrain and vegetation. Entities are not moved: one that
  stood on the ground may end up buried or floating. Place entities after the terrain is final, or respawn them
  with `snap_to_ground`.
- A mask must be an earlier layer in the list. A layer whose mask factor is zero is skipped.
- Vegetation only grows on bodies whose biome has `vegetation: true`, above the water line and below the tree line.
- Very large tree distances on small bodies can stop the engine; see
  [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
- Every body uses the same 24 vegetation archetypes; a recipe cannot add new species.
