# World generation

How the default world is made: the terrain function, rivers and lakes, where forest grows, how individual plants
are placed, and how terrain edits fit in. Source: `src/noise.rs`, `src/forest.rs`, `shaders/common.wgsl`.

<!-- UPDATE-AFTER-MERGE: the planet branch turns the world into a sphere with a
     Universe > Galaxy > StarSystem > Body hierarchy and a first-class `procgen` system. This page
     must then be rewritten around: how a body is described, how the height function is evaluated on
     a sphere, the procgen API for agents and scripts, and gravity. Keep the "CPU and GPU agree"
     section if the mirrored-function design survives; re-check every constant below against the code. -->

## Principles

1. **Everything is a function of position and seed.** There is no heightmap, no saved chunk, no placement file.
   `terrain_height(x, z)` can be called for any point at any time, in any order, and always gives the same answer.
2. **The CPU and the GPU compute the same thing.** Every world function exists in Rust and in WGSL with the same
   integer hash and the same 32-bit float arithmetic. The terrain you see (GPU) and the terrain you walk on, query
   and plant trees on (CPU) therefore match.
3. **Only changes are stored.** Terrain edits and entities are the only world data in a scene file.

Because of rule 2, a change to a world function must be made in both places. `src/noise.rs` and the first part
of `shaders/common.wgsl` are deliberately written line for line alike.

## Building blocks

| Function | What it is |
| --- | --- |
| `hash2(ix, iz, seed)` | Integer hash of a grid cell. The source of all randomness. |
| `vnoise_d(p, seed)` | Value noise with a quintic fade, returning the value in [-1, 1] and its two derivatives. |
| `fbm(p, octaves, seed)` | Fractal sum of value noise: each octave has half the amplitude and twice the frequency, rotated to hide the grid. |
| `erosion_fbm(p, octaves, seed)` | The same sum, but each octave is divided by `1 + |accumulated slope|^2`. Detail is suppressed on steep ground and kept on flat ground, which gives sharp ridges and smooth valleys that resemble eroded terrain without simulating erosion. |

## The height function

`terrain_height_base` adds several layers. Wavelengths are approximate.

| Layer | Wavelength | Contribution | Purpose |
| --- | --- | --- | --- |
| Base level | | 95 m | Keeps most land above the 40 m water level. |
| Continental | 21 km | +/- 120 m | Broad lowlands and uplands; lowlands below the water level become lakes. |
| Mountain mask | 9 km | 0 to 1 | Decides where mountains are allowed. |
| Mountains | 2.6 km, 9 octaves, eroded | up to 1250 m, times the mask | Mountain ranges. The noise is raised to the power 1.7 so peaks are sharp and foothills broad. |
| Mid hills | 1.5 km, eroded | +/- 75 m | Rolling relief everywhere. |
| Hills | 420 m, eroded | +/- 40 m, up to 80 m inside the mountain mask | Local hills. |
| Detail | 38 m | +/- 1.2 m | Small bumps underfoot. |

The highest ground within 3 km of the origin with the default seed is about 700 m; the highest peaks of the
world reach about 1800 m. Above 1300 m the biome becomes alpine and snow appears.

### Rivers and lakes

Rivers are not simulated. A low-frequency noise (7 km) is taken and the terrain is pulled down to 5 m below the water level
wherever that noise is close to zero. The zero line of a noise field is a set of long, winding, closed or
branching curves, which read as rivers. The carving is weaker inside mountains and fades out on ground more
than 60 m above the water level, so rivers appear in lowlands and do not cut canyons through peaks.

Water itself is a single flat plane at `water_level`. Any ground below it is under water, so lakes form in
continental lows and along the carved channels. Rivers do not flow or slope.

### The world edge

Within 3 km of the edge of the `world_size` square the terrain blends down to 60 m below the water level, so the
land is surrounded by ocean. Forest density is zero outside the square.

## Forest density and species

`forest_density(p, height, slope)` returns 0 to 1:

| Factor | Rule |
| --- | --- |
| Clearings | A 1.7 km noise decides forest versus meadow. Roughly the lower 30 % of the noise range is open, the upper half is full forest. |
| Tree line | Density fades out between 1050 m and 1300 m. |
| Shore | No forest within 1.5 m above the water level, full density from 5 m. |
| Slope | Fades out as the ground steepens from about 57 to 75 degrees. |
| World edge | Zero outside the world square. |

`conifer_factor(p, height)` decides the species mix: conifers take over between 260 m and 650 m of altitude,
shifted by a 2.3 km noise so the boundary is irregular.

`query_terrain` reports a biome label derived from these values:

| Biome | Condition (first match wins) |
| --- | --- |
| `water` | height below `water_level` |
| `alpine` | height above 1300 m |
| `conifer forest` | density above 0.4 and conifer factor above 0.5 |
| `broadleaf forest` | density above 0.4 |
| `meadow` | everything else |

The same functions drive the far canopy layer and the terrain colours, so the forest you see on a distant hillside
is where trees will actually stand when you get there.

## Vegetation placement

`generate_tile` in `src/forest.rs` fills one tile at a time, on a worker thread.

### Trees (128 m tiles, 4.2 m cells)

For each cell of a world-wide 4.2 m grid:

1. Hash the cell to get a jittered position inside it and a few random numbers.
2. Skip if outside the world, under water (below water level + 0.5 m), or inside a clearing made by a terrain edit.
3. Keep the tree with probability `0.95 x forest density`. In full forest that is one tree per 4.2 m cell,
   about 570 trees per hectare.
4. Choose the species: with probability `conifer_factor` a conifer (55 % spruce, 45 % pine); otherwise birch
   inside "birch patches" (a 400 m noise, 70 % birch there) and oak everywhere else.
5. Scale: 0.62 to 1.32 of the species' base size, slightly larger in dense forest.

A tile holds at most 1024 instances. Each tile evaluates 30 x 30 = 900 cells, so the limit is never reached.

### Ground cover (64 m tiles, 2.1 m cells)

For each cell of a 2.1 m grid:

1. A rock with probability 1.2 % on flat ground, rising to 9.2 % on steep ground. Rock size varies from 0.4 to 2.
2. Otherwise, on slopes gentler than about 60 degrees: a fern with probability `0.55 x density`, or a bush with
   probability `0.05 + 0.12 x density`. Meadows therefore have scattered bushes and no ferns.

Again 30 x 30 = 900 cells per tile, under the limit.

### Species

| Species | Base height | Trunk collision radius | Notes |
| --- | --- | --- | --- |
| oak | 19 m | 0.42 m | Broadleaf, wide crown. The default lowland tree. |
| birch | 17 m | 0.22 m | Broadleaf, pale bark, grows in patches. |
| pine | 26 m | 0.36 m | Conifer, high crown. |
| spruce | 22 m | 0.32 m | Conifer, branches almost to the ground. |
| bush | 1.6 m | none | Ground cover. |
| fern | 0.9 m | none | Ground cover, forest only. |
| rock | 1.4 m | 0.77 m | Ground cover; blocks the player. |

Meshes are generated once at start-up by `src/treegen.rs` from this table with fixed seeds, so every oak has
the same shape; individual trees differ by rotation, scale and tint.

### How many trees is that?

The default world is 6,400 km2. Sampling it on a 400 m grid (40,000 points in one `query_terrain` request,
which takes about 0.2 s) gives:

| | Share of the world |
| --- | --- |
| Broadleaf forest | 40 % |
| Conifer forest | 11 % |
| Meadow | 31 % |
| Water (lakes, rivers, the ocean border) | 17 % |
| Alpine | under 1 % |

The mean forest density is 0.50 and the highest sampled point is 1823 m. At one tree per 17.6 m2 in full forest
that is about 170 million trees, plus several hundred million ferns, bushes and rocks. They exist as a rule,
not as data: about 700,000 plants are in memory at any moment on the high preset and 1.5 million on ultra.

### Known placement flaw

Tiles are 128 m wide but hold exactly 30 cells of 4.2 m (126 m), so roughly one grid column in 64 falls between
two tiles and stays empty. From the air this shows as thin straight lines through dense forest. The same applies
to ground cover (64 m tiles, 30 cells of 2.1 m).

## Terrain edits

An edit is a circular stamp applied after the procedural height (`apply_stamps`):

- **flatten** blends the ground towards a fixed height: fully inside the radius, smoothly across the falloff ring.
- **raise** adds a height with the same blend.
- **clear** leaves the ground alone.

Flatten and clear stamps also remove vegetation: nothing is placed inside a clear stamp's radius, or inside a
flatten stamp's radius plus half its falloff. The grass and the far canopy layer respect the same stamps.

Stamps are applied in list order, so a later stamp works on the result of earlier ones. The list is sent to the
GPU (the first 128) and used by both height functions, so edited terrain behaves like natural terrain for physics,
queries and placement. Changing the list regenerates the vegetation around the camera.

![A flattened lakeside meadow with a village placed on it](images/village.jpg)

## Seeds

`seed` is a 32-bit number mixed into every hash. `seed 42` in the console (or the `seed` setting) gives an
unrelated world with the same character. Two machines with the same seed, `world_size` and `water_level` produce
the same world, because all generation uses integer hashes and 32-bit float operations that behave identically
across CPUs. GPU and CPU heights can differ by a fraction of a millimetre where a GPU evaluates trigonometry or
fused multiply-adds differently; this is not visible.

## Finding places

The world is large, and useful sites are easy to find with `query_terrain`, which accepts thousands of points per
call. A typical site search samples a grid and filters:

    autbot.exe call query_terrain "{\"points\":[[900,0],[920,20],[940,40]]}"

| Looking for | Filter |
| --- | --- |
| A building site | `biome` = `meadow`, `slope_deg` below 5, `underwater` false, `height` a few metres above `water_level` |
| Deep forest | `forest_density` = 1, `biome` contains `forest` |
| A viewpoint | high `height`, then check the view with a screenshot |
| A lake shore | neighbouring points with `underwater` true and false |

Places in the default world (seed 1337) used by the examples and screenshots:

| Place | x, z | What is there |
| --- | --- | --- |
| Default spawn | 0, 0 | Oak forest, 90 m altitude |
| Cabin clearing | 30, -40 | The scene `scenes/vertical_slice.json` |
| Lakeside meadow | 920, 20 | Open ground beside a lake, 58 m altitude; site of the example village |

![The lakeside meadow at 920, 20](images/lake.jpg)
