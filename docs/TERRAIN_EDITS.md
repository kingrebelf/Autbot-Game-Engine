# Terrain edits

A brush edit is a circle on a body's surface that flattens the ground to a height (`flatten`), lifts or lowers it
(`raise`) or only clears vegetation (`clear`). Agents make them with `edit_terrain` (and `undo_terrain`), the
console with `flatten`, `raise` and `clear`, the architect when it builds a town. Scenes and save games keep them
as a list (`terrain_edits`, see [SCENES.md](SCENES.md)). This page explains how they are stored and why there can
be tens of thousands of them.

The architect also uses short sloping segments for [road beds](ROADS.md#how-the-architect-grades-a-road).
These edits store the start and end of the bed (`kind: 3`, `road_end: [x, y, z]`). The grid includes the whole
segment. Where segments overlap, the closest centreline relative to road width sets the height. The bank
with the strongest influence sets the blend with the original ground.

A town on hills [grades its land](ARCHITECT.md#grading-the-land) with a lattice of `kind: 4` edits: discs 12 m in radius,
48 m apart, that blend out over 60 m. Each is a sloping plane, given like a road bed by two points: the disc's centre at
its height, and `road_end` ten metres up the slope. They come before the plots and the roads in the list.

## Limits

- Up to **262,144 edits** per scene (`Engine::MAX_TERRAIN_EDITS`). That is a sanity cap, not a budget: a height query
  visits only the edits near the point, so the cost of an edit is paid near it.
- `edit_terrain` refuses edit number 262,145; `load_scene` keeps the first 262,144 and reports a warning.
- An edit's radius is up to 5 km (console) and any size from the API.

Until December 2026 the cap was 128: every height query on the CPU and every height sample in the shaders looped
over all the edits, and the edits shared one GPU list (and one packed counter) with the cirque lakes and volcanoes.

## How they are stored

`src/stamp_grid.rs`, `shaders/planet.wgsl` (`edit_iter`, `stamp_height`, `vegetation_mask`).

Each body's edits are compiled into a `Stamps`: the list in the order the edits were made, plus a **hash grid**.

- **Cells.** The grid divides the body-fixed position into 3D cells of 64 m. A cell is the integer part of the
  position (a `WPos`) shifted right by 6, so which cell a point is in is exact at any planet radius.
- **Membership.** Each edit is listed in every cell that the box round its reach overlaps. The reach is the radius
  plus the falloff (or the vegetation mask's reach, whichever is larger) plus 2 m for rounding.
- **Big edits.** An edit whose box would cover more than 64 fine cells (radius plus falloff above roughly 100 m:
  town and field clearings) goes in a second grid of 1024 m cells in the same table, and one above about 1.5 km
  (a 5 km flatten) in a third grid of 16 km cells. Only one too big even for that (above about 25 km) goes in a
  short list that every query checks. A grid that holds no edits is not looked up.
- **Order.** A flatten blends towards its height from what the edits before it made, so edits must apply in the
  order they were made. Each cell lists its edits in that order, and a query merges its cells' lists from the
  three grids and the big list by index. An edit that does not reach the point changes nothing there, so
  the result is identical, to the bit, to the old loop over every edit (`stamp_grid::tests::grid_matches_the_plain_loop`).
- **Adding one at a time.** `edit_terrain` adds to the body's list without re-indexing it: the new edit waits in a
  tail of up to 64 that queries check one by one, and the grid is rebuilt when the tail fills. A `batch` of 5,000
  `edit_terrain` calls therefore costs about 80 rebuilds, not 5,000. `undo_terrain` takes the last edit off the
  same way. Loading a scene compiles each body's list once.
- **Sharing.** A `Stamps` is never changed in place. Threads that build plants, rocks, caves and navigation hold an
  `Arc<Stamps>`; a change makes a new one (with a new `generation()`), sharing the grid where it can.

## On the GPU

One storage buffer (`stamp_buf`, binding 1 of the globals) holds:

| Part | Contents |
| --- | --- |
| header (3 x vec4u) | number of edits, cirque lakes, volcanoes, table mask; table start, index start, big list start and length; grids in use |
| records 0..256 | the cirque lakes near the camera (written every frame) |
| records 256..512 | the volcanoes above the horizon (written every frame) |
| records 512.. | the edits of the bodies being drawn, 48 bytes each |
| road segments | one extra vec4 per road edit for the body-fixed offset and rise to the other end |
| hash table | one vec4u per slot: key (cell, grid level, GPU body), first index, count; at most half full |
| index words | each cell's edits, ascending, then the big list |

The edits, the table and the index words are built (`GpuEdits::build`) and uploaded only when a body's edits
change; the buffer grows to the next power of two when needed. The lake and volcano counts no longer ride in
`G.world.w` (which is now unused), so neither is capped by the number of edits. The CPU and the shaders use the
same cell size, key and hash, and the GPU's heights match the CPU's within 0.3 mm over 8,000 points under 5,000
edits on two bodies (`stamp_grid::tests::gpu_heights_match_the_cpu_with_thousands_of_edits`, which runs the real
planet.wgsl in a compute shader).

## What it costs

Measured on the cloud test machine (4 cores, lavapipe software Vulkan, so the GPU numbers are CPU time):

| | 0 edits | 10 | 2,025 | 10,000 |
| --- | --- | --- | --- | --- |
| `apply_stamps` per query (unit test, CPU) | | 47 ns | | 480 ns (all inside a 6 km patch) |
| `query_terrain`, 10,000 points (round trip) | 208 ms | 212 ms | 250 ms | 259 ms |
| frame, hillside view, `ground_cache` off (best of 6) | 1,716 ms | 1,760 ms | 1,743 ms | 1,872 ms |
| `load_scene` with the edits (round trip) | | 90 ms | 99 ms | 148 ms |

The frame numbers come from `profile` at 960x540, `low` preset, looking at a 270 m terraced grid of 2,025 edits (45 x
45 flattens 6 m apart, a raised kerb every fifth row) and then a 600 m grid of 10,000 that fills the view. With
`ground_cache` off every terrain vertex works its height out again every frame; on lavapipe the frame is dominated
by vegetation and shadows, and repeated runs differ by about 5%. A `batch` of 5,000 `edit_terrain` calls took 74 ms.

In the GPU unit test (planet.wgsl's `stamp_height` and `vegetation_mask` in a compute shader, 2M evaluations on
lavapipe), points round a group of 10 edits cost 44 ms (9 ms with no edits at all), 86 ms with 4,983 more edits
elsewhere on the planet, and 365 ms inside a district packed with 5,000. The step from 44 to 86 ms is the lookup in
the two coarser grids, which the far set uses and the 10 do not; on the CPU the same comparison is 56 ns against
42 ns per query (noise).

The cost of a query follows the edits near the point, not how many there are in all: points round a group of 10
edits cost the same whether or not thousands more lie elsewhere. Inside a district packed with edits each point
visits the few that reach it.

## Tips

- Prefer many small edits that follow the land (a flatten per plot, a string along a road) over one huge flatten:
  huge edits are checked by every query on the body.
- A flatten stores an absolute height. Take it from `query_terrain` at the spot (or leave `height` out, which uses
  the ground at the centre).

## Pictures

The same meadow hillside before and with 2,025 flatten edits (45 x 45 terraces, 6 m apart, a raised kerb every
fifth row), rendered headless:

![before](images/terrain_edits_before.jpg)
![2,025 edits](images/terrain_edits_2025.jpg)
