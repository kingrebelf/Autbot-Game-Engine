# Vegetation

The forest is the reason this engine exists: over a million trees, bushes, ferns, flowers and rocks around the
camera on the high preset and more than ten million on extreme, each a real instance with its own position,
size and rotation. This page explains what there is, where it grows and how it is drawn.

![Every species, from the scene scenes/species_lineup.json](images/species.jpg)

## Contents

- [The 64 archetypes](#the-64-archetypes)
- [Generated meshes and textures](#generated-meshes-and-textures)
- [Where things grow](#where-things-grow)
- [How a forest is laid out](#how-a-forest-is-laid-out)
- [Tiles and streaming](#tiles-and-streaming)
- [Levels of detail and impostors](#levels-of-detail-and-impostors)
- [Cross-fading between levels](#cross-fading-between-levels)
- [Culling](#culling)
- [Grass and the far canopy](#grass-and-the-far-canopy)
- [Vegetation as entities](#vegetation-as-entities)
- [Settings](#settings)
- [Limits](#limits)

## The 64 archetypes

An archetype is one generated model. Every plant in the world is an instance of one of them. (An instance keeps
six bits for its archetype, so the list is full.)

| Group | Archetypes |
| --- | --- |
| Temperate broadleaf trees | `oak` (20 m, spreading: the oak of edges and open ground), `oak2` (23 m, a long clean bole and a narrow crown: the oak of the closed wood), `birch`, `birch2` (the same pair), `beech` (26 m), `maple` (17 m), `willow` (15 m) |
| Conifers | `pine` (27 m), `pine2` (24 m, high crown), `scots_pine`, `spruce` (25 m), `spruce2` (18 m), `fir` (30 m), `larch` (27 m) |
| Tropics and dry country | `kapok` (46 m), `mahogany`, `fig`, `mangrove`, `bamboo`, `banana`, `tree_fern`, `coconut_palm`, `date_palm`, `fan_palm`, `acacia`, `baobab`, `joshua_tree`, `yucca`, `saguaro`, `prickly_pear`, `barrel_cactus` |
| Dead trees | `snag`, `snag2` |
| Shrubs | `bush`, `sapling`, `dwarf_birch`, `dwarf_willow`, `heather`, `sagebrush` |
| Ground plants | `fern`, `tallgrass`, `bunchgrass`, `flower` (white), `flower2` (yellow), `herb`, `mushroom` |
| Litter | `leaflitter`, `drift`, `cones`, `twigs`, `pebbles`, `mosspad`, `turf`, `mound` |
| Stones | `rock`, `boulder`, `drystone`, `dryboulder`, `frostblock` |
| Dead wood | `log`, `stump`, `fallen`, `windthrow` |
| Animals | `fauna` (one archetype for all of them; the thirteen large kinds have meshes and draw lists of their own behind it: `src/beasts.rs`) |

Trees are scaled between 0.3 and 1.5 times the base model (up to 1.9 in old growth), so a forest has thickets,
mature trees and a few giants. Tree trunks, rocks, boulders, logs and stumps block the player; leaves and small
plants do not.

`describe_engine` lists the archetype names of the running build under `species`.

## Generated meshes and textures

There are no plant models. At start-up the engine builds everything from its rules and a set of photographs:

- **Meshes** (`src/treegen.rs`): each tree grows from a seed as a skeleton of trunk, limbs, branches and twigs,
  skinned with tubes; foliage is cards (flat quads carrying the picture of a bough end) placed along the twigs. Next to
  you the lower boughs are single leaves on their twigs.
- **Leaves, needles, ferns, flowers and bark** (`src/plantscan.rs`, `src/vegtex.rs`): photographs of the real thing,
  public domain scans from ambientCG and Poly Haven. The bough ends are put together leaf by leaf from photographed
  leaves, each with its relief and the light it lets through; barks carry their colour, height and roughness. The barks
  are listed in `assets/scans/SOURCES.json`, the leaves in `assets/scans/plants/leaves/SOURCES.json`, and
  `tools/scans/plants.py` cuts and packs them. Stone and moss are the scans the ground is laid with. Larch, palms, bamboo, heather and a few others are still drawn by rule.
- **Impostors** (`src/impostor.rs`): every tree is rendered from 8 directions around it plus from above into a
  1024 x 1024 atlas with colour, normals and depth. Distant trees are drawn from this atlas.

### From a leaf in your hand to a crown on a hill

- A leaf is a thin sheet: it is lit on the side that faces the sun, glows yellow-green when the sun is behind it, and is
  dark in the shadow of another. The deeper a leaf hangs in the crown, the less sky and sun it gets.
- Close by, the leaf pictures hold the distance to the leaf's rim, which gives a sharp outline at any size. Once a pixel
  is wider than a few of their texels, the smaller pictures hold the share that leaves cover instead (`COVER_MIP`), and
  that share of the pixels is drawn. By then a broadleaf spray's picture is an even oval, so its leaves are drawn in tufts
  a hand or two across with sky between them (`spray_lace`); the tufts lie in the crown, not on the card.
- On an impostor the boughs are drawn again as cells in the space of the crown (`imp_boughs` in `shaders/veg.wgsl`): each a
  dome with a dark cleft round it, fading out as it shrinks to a pixel. The baked pictures alone run together into a pad.
- Further off every leaf-sized piece of a spray still has a lean and a tone of its own, sprays seen edge-on are left out,
  and the greens drift over a crown from yellowish to bluish.

## Where things grow

Placement is a pure function of position and the body's seed (`generate_tile` in `src/forest.rs`), so the same
tree stands in the same place every time, and nothing is stored.

![A meadow at the forest edge](images/meadow.jpg)

**Forest density** (0 to 1) comes from the body's biome rules ([PROCGEN.md](PROCGEN.md#biome-rules)): a
large noise separates forest from meadow, and density falls to zero above the tree line, near the water line,
on steep slopes, in natural clearings and inside terrain edits that clear vegetation.

**Trees** are sown on a grid of 4.2 m cells, one jittered candidate per cell. Which of them stand, how big they are
and of what kind follows the rules of the next section. On bodies with biomes ([PROCGEN.md](PROCGEN.md#biome-rules))
each biome lists its species; the weights below apply on top.

**Ground cover** is tested on a grid of roughly 2 m cells, one item per cell at most: boulders and rocks (more
on steep and rocky ground), logs, stumps and twigs in forest, ferns in moist forest and along water, bushes and
saplings at forest edges, herbs, white flowers and mushrooms on the forest floor, tall grass and yellow flowers
in meadows. On steep ground, on bodies without vegetation and far above the tree line only stones appear.

Bushes stand in clumps, since shrubs spread from the root, and are thickest along the edge of a wood. In the gaps of
the canopy seedlings, bushes, herbs and tall grass crowd in. Seedlings come up within a few metres of the trees that
shed the seed, and neither they nor bushes grow through a trunk. Conifer woods of the north and the mountains
have a knee-high carpet of bilberry. Around these the finest layer (0.5 m cells) lays leaf litter, cones, twigs,
moss, pebbles and turf. The litter's leaves are the photographed ones, each bent on a small grid and browned as they dry.
The same holds wherever no tree stands within about 6 m (`sun` in `forest.rs`): islands of shrubs, tussocks and herbs of the
biome, and open ground between them. The bare floor of an old wood (a variant's `under` below 1) counts only in the shade.

`query_terrain` reports a biome label per point: `water`, `alpine` (above the snow line), `conifer forest` or
`broadleaf forest` (density above 0.4), `meadow`, and on bodies without vegetation `rock` or `barren`.

## How a forest is laid out

![Inside a broadleaf forest laid out by competition for light: old trees, saplings, gaps](images/forest_ecology.jpg)

The rules are those of a real wood (`generate_plants` and `Rivals` in `src/forest.rs`):

- **Room.** Every crown needs its place. Two trees may stand no closer than 66 % (in the wet tropics, where crowns stand in storeys, 45 %) of the sum of their crown radii, so
  twigs interlock and limbs do not, and no trunk ever stands in another. Of two that are too close the larger wins.
  In dry country the roots compete further out, so savanna trees and desert plants keep a wide distance.
- **Self-thinning.** Seeds land nearly everywhere under closed canopy, and the contest for room decides who stays. A
  young stand is therefore dense and an old one open, without a density being set for either.
- **Shade.** The loser of the contest dies, unless its kind bears shade: beech, fir, spruce and maple (and tree
  ferns, bananas and mahogany in the tropics) wait as small trees under the canopy, oaks now and then, birches,
  pines and larches never.
- **Age and gaps.** Stands share an age over about 150 m. In them, fallen giants have left gaps of 15 to 40 m, about
  a tenth of the area, where everything starts again as a thicket. In old stands one tree in 16 is a giant.
- **Succession.** Birch, pine, larch and willow need light: they come first into gaps, young stands and edges. Beech,
  fir and spruce take over the interior as it ages.
- **Growth form.** Among others a tree grows a long bole and a narrow crown (`oak2`, `birch2`, `pine2`, `spruce2`), at the
  edge and in the open it spreads.
- **Moisture and aspect.** Beech, maple and spruce like moist ground, oak and pine dry ground. Slopes that face the
  nearer pole are cool and moist, those that face the equator warm and dry, in either hemisphere; the effect fades
  out towards the equator.
- **Water.** Within about 30 m of a river in temperate country willow and birch form a belt, through grassland too.
- **River stones.** A running river lies in its own gravel and stones, from half a metre deep to the foot of the bank, in
  bars with clean stretches between; upland rivers carry more and larger ones (`strand_stone` in `src/forest.rs`).
- **Tree line.** In the last stretch below it trees are low and stand huddled in clumps with open ground between.

All of it is worked out from the hashes of the neighbouring cells and the conditions at the tree's own spot. No
neighbouring terrain is evaluated and nothing depends on the tile, so tiles agree across their seams. The test
`trees_keep_their_distance` checks the spacing over tile seams and that stands thin out as they grow;
`tile_time` (ignored, run by hand) prints what a tile costs.

The far canopy is painted from the forest density alone; it does not know single gaps.

**Open ground.** Where nothing mows or grazes, thickets of small oak, birch, maple and beech (whichever the biome lists)
come up in green, mild country (`brush` in `src/forest.rs`). Groups of fields stand in a glade (`procgen::GLADE`), not in
cleared town ground, so rough grass, herbs and bushes grow up to the crops, and field hedges carry bushes and trees.

**Fields.** Grain stands in patches of different height and tone, laid flat in places by wind and rain (`crop_stand` in
`shaders/grass.wgsl`), with the sprayer's two wheel tracks open every 12 m, and wild grass grows up to the edge.

**Meadows up close.** Where wild grass is dense and not a bunchgrass, its long blades and undergrowth stand taller and
wider (`lush` in `shaders/grass.wgsl`), and within some 25 m the ground between them is dead grass in the shade (`thatch`
in `shaders/terrain.wgsl`). Mown lawns, woodland grass, crops and straw-coloured grassland keep their own.
Nearly half of the short blades within 9 m are last year's, lying flat (`lying`). A field's edit is no lawn (`drained_run` in
`shaders/planet.wgsl`): pastures and margins are meadow. The near grass is drawn before the terrain, whose pixels are dear, and
the far sward after it.

**Trees on exposed ground.** On crests and steep faces (`lie_of_land` in `src/forest.rs` below -0.15) trees stay up to 42%
smaller: the soil is thin there and the wind never rests.

**Meadows from the air** (`meadow_mosaic` in `shaders/terrain.wgsl`). Past the reach of the blades, open wild grass is
painted as a mosaic: patches of tall and of grazed grass about 11 m across with clear edges, low shrubs 5 m apart that
keep company in the tall grass, and tussocks 2.7 m apart, each with its own light and shade. Each fades out when a pixel
covers too much ground, judged by the pixel's mean footprint and not by its long side: at a flat view the long side alone
would wipe out what the short side still shows. Single tufts fray every outline. A town's green gets no
shrubs, only tufts and dark damp hollows; its paths are real ones (`src/architect/trails.rs`). Cost: at most three noise
lookups and one of the noise texture for a pixel of open grass farther than 45 m.

## Tiles and streaming

Vegetation is generated in tiles that lie on the six faces of the planet's cube-sphere: tree tiles are about
128 m across, ground-cover tiles about 64 m. A tile holds at most 1,024 instances.

Worker threads generate the tiles around the camera, nearest first, and upload them into a fixed pool of GPU
memory; tiles that fall out of range are reused. On the high preset the pool has about 8,800 tile slots
(144 MB) and holds about 1.2 million instances. `get_state` reports `streaming.pending_tiles`; `screenshot`
waits until it is zero. Terrain edits and recipe changes regenerate the affected tiles.

## Levels of detail and impostors

Each tree has four levels:

| Level | What is drawn | Example: spruce | Used |
| --- | --- | --- | --- |
| LOD 0 | the full mesh | tens of thousands of triangles | closer than `lod0` |
| LOD 1 | a reduced mesh | several thousand triangles | up to `lod1` |
| LOD 2 | an impostor: two crossed billboards and a top cap from the atlas | 4 triangles | up to `lod2` |
| LOD 3 | a single camera-facing billboard | 2 triangles | to `tree_distance` |

The impostor picks the atlas view closest to the direction you are looking from, and uses the stored normals and
depth so that it is lit and shadowed like the real tree. Two views are never blended evenly, which would blur both: each tuft of leaves shows one or
the other (`imp_pick`). Sky shows between the outer sprays (`imp_lace`), and the boughs have tufted edges and dark
clefts (`imp_boughs`), because single leaves are finer than the atlas's texels. Ground cover has simpler levels and is drawn to
`ground_distance`.

## Cross-fading between levels

A tree never pops from one level to the next. Over the last part of each distance band both levels are drawn
with complementary dither patterns, which temporal anti-aliasing turns into a smooth blend. `lod_jitter`
(default 0.12) varies the switch distance per tree so that the change does not form a visible ring.

Far away, trees are smaller than a few pixels. `tree_thin_pixels` (default 4) starts removing a growing share of
them below that size and enlarges the survivors to keep the forest's cover, down to the share in
`tree_thin_min_keep`.

## Culling

Every frame two compute shaders decide what is drawn, entirely on the GPU:

1. `shaders/cull_tiles.wgsl` tests each tile against the view, the shadow cascades and last frame's depth pyramid.
2. `shaders/cull.wgsl` tests each instance of the surviving tiles, picks its level of detail and appends it to
   the draw list of that archetype and level.

The draw lists are rendered with indirect draws; the CPU never touches individual trees. See
[PERFORMANCE.md](PERFORMANCE.md).

## Grass and the far canopy

- **Grass** is a separate system: blades are generated on the GPU in a ring around the camera out to
  `grass_distance`, follow the wind and respect terrain edits. It grows in clumps of about a metre: the blades of a
  clump share their height and shade and lean away from its middle, and no two clumps are alike. In dry country
  (savanna, steppe) clumps are bunchgrass with thin ground between them, and where the biome leaves the soil bare
  single tussocks still stand about a stride apart in it. Turf and tufts there are cured straw. From early summer until
  winter some clumps send up stems with seed heads, green at first and straw when ripe.
  Within 9 m a blade bends in five steps and shows its keel, ribs and withered tip. A `glade` edit keeps its grass
  (`grass_mask` in `shaders/planet.wgsl`); every other edit clears it.
- **Fields** of planned towns bear crops grown by the same system: ripe grain with ears, young grain, vegetables and rice
  in their drill rows, stubble, and grazed pasture. A field is a terrain edit of its own kind (`procgen::CROP`), which
  `crop_ground` in `shaders/planet.wgsl` finds; `crop_look` in `shaders/grass.wgsl` says how each crop is built. The rows
  stand on those painted on the soil (`crop_rows` in `shaders/entity.wgsl`). Vines and bare furrows are painted only.
- **The far sward** carries grass on to 3.2 times `grass_distance` (200 m at most): clumps of upright cards cut into
  blades rise where the blades thin out, so hillsides and skylines are grassy, not smooth.

![Dry steppe: tussocks of feather grass and bunchgrass, sage, bare soil between them](images/steppe.jpg)

- **Beyond `tree_distance`** the terrain shader paints forest onto the ground from the same density function
  (a canopy layer raised by `canopy_height`), so distant hills, and the whole planet from orbit, show forest
  exactly where trees stand when you get there. The layer is drawn as single crowns, groups and clusters of crowns
  with shadowed gaps between them, each fading to its mean tone once it is smaller than a pixel (see
  [PROCGEN.md](PROCGEN.md#biome-rules)).

## Vegetation as entities

Any archetype can be placed by hand as an entity, with the mesh name `tree:<archetype>`:

    autbot call spawn_entity '{"mesh":"tree:beech","position":[30,0,-12],"snap_to_ground":true,"scale":[1.2,1.2,1.2]}'

The scene `scenes/species_lineup.json` places one of each, which is what the picture at the top shows:

    autbot.exe --scene scenes\species_lineup.json

`census` (console: `census 200`) counts the generated instances by species within a radius of the player. It
only counts tiles that are loaded.

## Settings

| Setting | Effect |
| --- | --- |
| `tree_distance` | how far trees are drawn (100 to 20,000 m) |
| `ground_distance` | how far bushes, ferns, rocks and other ground cover are drawn |
| `grass_distance` | radius of the grass |
| `lod0`, `lod1`, `lod2` | distances where a tree switches to the next level |
| `lod_jitter` | per-tree variation of those distances |
| `tree_thin_pixels`, `tree_thin_min_keep` | thinning of very distant trees |
| `canopy_height` | height of the painted far canopy |
| `wind` | strength of the sway |

All of them are listed with ranges in [SETTINGS.md](SETTINGS.md); the quality presets set most of them.

## Limits

- The 64 archetypes are fixed in the source. Imported glTF models are entities, not part of the instanced forest.
- Every tree of one archetype has the same shape; variety comes from the second growth forms, scale, rotation
  and tint.
- Vegetation does not grow or spread. Trees can be felled (`src/destruction.rs`); terrain edits (`flatten`, `clear`)
  remove plants inside a circle. Trees felled in a save made before the layout changed may name places where no
  tree stands now; those are ignored.
- Wind bends vegetation; nothing else interacts with it.
- With `tree_distance` at `ultra` or `extreme` values, moving to a smaller body can stop the engine: see
  [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
