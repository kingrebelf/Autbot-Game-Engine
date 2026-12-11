# Vegetation

The forest is the reason this engine exists: over a million trees, bushes, ferns, flowers and rocks around the
camera on the high preset and more than ten million on extreme, each a real instance with its own position,
size and rotation. This page explains what there is, where it grows and how it is drawn.

![Every species, from the scene scenes/species_lineup.json](images/species.jpg)

## Contents

- [The 24 archetypes](#the-24-archetypes)
- [Generated meshes and textures](#generated-meshes-and-textures)
- [Where things grow](#where-things-grow)
- [Tiles and streaming](#tiles-and-streaming)
- [Levels of detail and impostors](#levels-of-detail-and-impostors)
- [Cross-fading between levels](#cross-fading-between-levels)
- [Culling](#culling)
- [Grass and the far canopy](#grass-and-the-far-canopy)
- [Vegetation as entities](#vegetation-as-entities)
- [Settings](#settings)
- [Limits](#limits)

## The 24 archetypes

An archetype is one generated model. Every plant in the world is an instance of one of them.

| Group | Archetypes | Size of the base model |
| --- | --- | --- |
| Broadleaf trees | `oak` (20 m), `oak2` (16 m, low and spreading), `birch` (18 m), `birch2` (14.5 m), `beech` (24 m), `maple` (17 m) | |
| Conifers | `pine` (27 m), `pine2` (22 m, high crown), `spruce` (25 m), `spruce2` (18 m) | |
| Dead tree | `snag` (13 m) | |
| Shrubs | `bush` (2.1 m), `sapling` (3.2 m) | |
| Ground plants | `fern` (0.85 m), `tallgrass` (0.75 m), `flower` (white, 0.34 m), `flower2` (yellow, 0.30 m), `herb` (0.12 m), `mushroom` (0.11 m) | |
| Stones | `rock` (0.55 m), `boulder` (2.3 m) | |
| Dead wood | `log`, `stump`, `twigs` | |

Instances are scaled between 0.38 and 1.5 times the base model for trees, so a forest has saplings, mature trees
and a few veterans. Tree trunks, rocks, boulders, logs and stumps block the player; leaves and small plants do not.

`describe_engine` lists the archetype names of the running build under `species`.

## Generated meshes and textures

There are no model or image files. At start-up the engine builds everything in about two seconds:

- **Meshes** (`src/treegen.rs`): each tree grows from a seed as a skeleton of trunk, limbs, branches and twigs,
  skinned with tubes; foliage is cards (flat quads carrying a leaf-cluster texture) placed along the twigs.
  All archetypes together are about 370,000 vertices and 310,000 triangles.
- **Textures** (`src/vegtex.rs`, `src/groundtex.rs`): 10 bark and surface materials, 13 leaf and plant cards and
  8 ground materials, each with colour, normal and roughness, painted procedurally.
- **Impostors** (`src/impostor.rs`): every tree is rendered from 8 directions around it plus from above into a
  1024 x 1024 atlas with colour, normals and depth. Distant trees are drawn from this atlas.

## Where things grow

Placement is a pure function of position and the body's seed (`generate_tile` in `src/forest.rs`), so the same
tree stands in the same place every time, and nothing is stored.

![A meadow at the forest edge](images/meadow.jpg)

**Forest density** (0 to 1) comes from the body's biome rules ([PROCGEN.md](PROCGEN.md#biome-rules)): a
large noise separates forest from meadow, and density falls to zero above the tree line, near the water line,
on steep slopes, in natural clearings and inside terrain edits that clear vegetation.

**Trees** are tested on a grid of roughly 4 m cells. A tree stands in a cell with a probability that depends on
density and on a "thicket" noise, giving open mature stands with trees about 8 m apart in some places and young
thickets about 4.5 m apart in others. The species is drawn from weights:

| Species | Favoured by |
| --- | --- |
| oak | broadleaf areas, drier ground, low altitude |
| beech | its own stands (a separate noise), forest interior |
| maple | moist ground |
| birch | forest edges, thickets, a little everywhere |
| spruce | conifer areas, moist ground |
| pine | conifer areas, dry ground and dry ridges |
| snag | rare everywhere, a little more among conifers; a biome can list `snag` in its `vegetation` for leafless standing trees (tropical dry forest does) |

Conifers take over with altitude (`conifer_line` in the biome). Oak, birch, pine and spruce each have a second
growth form that is used for 45 % of their trees. Trees in a stand share an age, edges and thickets are younger,
about one tree in 16 is a veteran and one in ten a suppressed understorey tree.

**Ground cover** is tested on a grid of roughly 2 m cells, one item per cell at most: boulders and rocks (more
on steep and rocky ground), logs, stumps and twigs in forest, ferns in moist forest and along water, bushes and
saplings at forest edges, herbs, white flowers and mushrooms on the forest floor, tall grass and yellow flowers
in meadows. On steep ground, on bodies without vegetation and far above the tree line only stones appear.

`query_terrain` reports a biome label per point: `water`, `alpine` (above the snow line), `conifer forest` or
`broadleaf forest` (density above 0.4), `meadow`, and on bodies without vegetation `rock` or `barren`.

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
| LOD 0 | the full mesh | 33,776 triangles | closer than `lod0` |
| LOD 1 | a reduced mesh | 5,370 triangles | up to `lod1` |
| LOD 2 | an impostor: two crossed billboards and a top cap from the atlas | 4 triangles | up to `lod2` |
| LOD 3 | a single camera-facing billboard | 2 triangles | to `tree_distance` |

The impostor picks the atlas view closest to the direction you are looking from, and uses the stored normals and
depth so that it is lit and shadowed like the real tree. Ground cover has simpler levels and is drawn to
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
  `grass_distance`, follow the wind and respect terrain edits.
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

- The 24 archetypes are fixed in the source. Imported glTF models are entities, not part of the instanced forest.
- Every tree of one archetype has the same shape; variety comes from the second growth forms, scale, rotation
  and tint.
- Vegetation does not grow, burn or fall, and cannot be cut down. Terrain edits (`flatten`, `clear`) remove it
  inside a circle.
- Wind bends vegetation; nothing else interacts with it.
- With `tree_distance` at `ultra` or `extreme` values, moving to a smaller body can stop the engine: see
  [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
