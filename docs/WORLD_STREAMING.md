# World streaming

A planet full of towns does not fit in one frame. World streaming cuts every body's surface into cells, keeps
the entities of the cells near the camera live (in the list every frame walks, draws and simulates) and puts
the rest away in the **world store**: compactly in RAM, and on disk when RAM runs short. As the camera comes
near, a cell's entities come back. The frame's cost follows what is near, not what exists.

![20,000 tall cubes over 6 km, world streaming off: every one is live and drawn](images/world_streaming_off.jpg)
![The same with world streaming on: only the cells within the live radius (600 m here, the tree distance) are live](images/world_streaming_on.jpg)

The code is in `src/world/`: `cells.rs` (the cell grid), `store.rs` (the store and its thread), `stream.rs`
(what should be live) and `mod.rs` (the engine side: the per-frame step, tools, saves).

## Cells

Each body's surface is a cube-sphere, like the terrain: six faces, each an `n` x `n` grid, with `n` from the
body's radius so a cell is about `cell_size` metres across (256 m by default; on Terra `n` = 1963, so 23 million
cells, of which only those holding something take memory). The cube is mapped with equal angles, so cells near
face edges are not stretched (the largest is about 1.4 times the area of the smallest).

A cell is named by `CellKey {body, layer, face, i, j}`, shown as `body:layer:face:i:j`. `layer` 0 is the
surface; interiors will get their own layers. An entity belongs to the cell under its site position (`x`, `z`);
its height does not matter.

## What streams

| Entity | Streams? |
| --- | --- |
| static, no script (buildings, props, trees placed as entities, lamps) | yes |
| dynamic, asleep (a crate that has come to rest) | yes |
| dynamic, moving | no, until it rests |
| has a script (`init` / `update`) | no: a script expects to run every frame |
| an NPC with a behaviour (`spawn_npc`, `npc_behave`) | no: it keeps walking its schedule |
| `stream: false` | never |
| `stream: true` | always (even with a script), unless an NPC behaviour drives it |
| vehicles, the player | not entities: always live |

Entities with lights stream: only the 64 nearest lights are drawn anyway. Script functions (`exists`, `find`,
`tagged`, `get_pos`...) see live entities only.

## Each frame

At the start of every frame (also while paused), in about 0.1 ms:

1. The camera's velocity is estimated (a jump of more than a few hundred metres in one frame counts as a
   teleport, not speed).
2. The cells wanted live are those within the **live radius** of the camera plus a corridor along its velocity
   reaching `stream_lookahead_s` seconds ahead (4 s: a car at 30 m/s has the next 120 m loaded before it gets
   there). Each gets a priority: distance, with cells ahead before those behind.
3. Wanted cells that are not live are decoded on the store's thread. Finished ones are brought live nearest and
   ahead first, whole cells at a time, at most `stream_apply_per_frame` entities a frame (at least one cell).
4. A slice of the live list (a sixth, at least 4,096 entities) is looked through for entities whose cell is
   now beyond **1.25 times** the radius: those go to the store and are encoded on the thread. The gap between
   the radii stops a camera on a cell border from loading and unloading the same cell over and over. The scan
   only runs while the camera moves or the live list grows.

The live radius is `stream_radius` (1500 m), at least `ground_distance` and two cells, and at most
`tree_distance` (beyond the trees the world is far scenery). If the cells inside it hold more than
`live_entity_budget` entities (60,000), the radius in use shrinks until they fit (`get_state` reports
`world.budget_limited: true`) and grows back when there is room.

The store's thread is one plain `std::thread` (not the frame pool or rayon's global pool, which the frame
needs). It never touches the GPU.

## The store

A stored cell's entities are kept as JSON lines (one entity per line): adding an entity to a far cell is
appending a line, and a cell goes to disk and back as it is. A city cell of 3,000 building parts is about
0.6 MB. When the store holds more than `world_memory_mb` (512 MB) in RAM, the least recently used cells are
written to `cache/world/w<process id>/` and read back on demand; the folder is removed when the engine stops.

Every change to a stored cell bumps its revision; work from the thread for an older revision is dropped and
asked for again, so an edit made while a cell is loading is never lost.

## Tools and unloaded entities

- `spawn_entity` (and `batch` of them) puts an entity whose cell is far straight into the store; it does not
  count against the 20,000 live entity limit. So a town can be built away from the camera, and 50,000 entities
  spread over 20 km are no problem.
- `get_entity`, `update_entity` and `delete_entity` work on unloaded entities by id; `get_entity` then adds
  `unloaded: true` and the `cell`. An update that moves the entity into a near cell brings it live.
- `query_entities {include_unloaded: true}` also searches the store (default false: only live entities; slower,
  as stored cells are decoded). `update_entities` and `delete_entities` take `include_unloaded` too; their
  default is true when the filter is by `ids`, false otherwise.
- `apply_impulse` on an unloaded entity brings it back live first.
- Loads arrive from the store's thread in real time, not in simulated frames: `step` does not wait for them
  (a `step {frames: 600}` call takes milliseconds), but `screenshot`, `profile` and every tool that settles
  streaming first do, and `wait` lets them in.
- `clear_settlement` removes a town's parts wherever they are kept.
- `world_stats` (also `get_state` -> `world`): live and stored entities and cells, RAM and disk bytes, loads in
  flight, the radius in use, camera speed and look-ahead, the last cells loaded.
- `world_cells {x?, z?, radius?, state?}`: the cells around a point with their state (`live`, `loading`,
  `ready`, `unloading`, `ram`, `disk`, `empty`), counts, bytes and last visit.
- Console: `world` prints the numbers; `world off` brings every stored entity back and stops streaming.

## Saves

The store is the record of everything changed over the procedural world, so saves hold all of it:
`save_scene`, `get_scene` and `save_game` list **every** entity, live or stored (sorted by id), as before; terrain
edits and destruction records were already in the scene. A new `world` section records when each cell was last
live on the simulation clock:

```json
"world": {"cell_size": 256, "cells": [{"body": "", "layer": 0, "face": 2, "i": 981, "j": 977,
                                        "last_visit": {"day": 3, "time": 14.2}}]}
```

When a scene with entities loads, a new store starts and the far entities go into it at once, so a save of a big
world loads without passing through the live limit. Files with more than 5,000 entities are written compactly
(no indentation). Saves are format 2 (`autbot_save: 2`); format 1 saves load unchanged.

Why one file and not a sidecar per save: it stays one atomic write, agents and `scene_diff` read saves as they
always did, and the store's text is the same size inside the scene as beside it. A sidecar makes sense when saves
approach the 256 MB load limit (about 800,000 entities).

## Catch-up hook

When a cell comes back, `world::on_cell_load(engine, cell, elapsed_days)` is called with the simulated days
since it was last live (`None` the first time). It is where the catch-up simulation of districts nobody watched
(NPC schedules, crops, decay) will go; today it only records the last loads for `world_stats`.

## Settings

| Setting | Default | |
| --- | --- | --- |
| `world_streaming` | true | Off keeps every entity live (and brings stored ones back). |
| `cell_size` | 256 m | Changing it brings every stored entity back and starts again with the new grid. |
| `stream_radius` | 1500 m | Clamped to `ground_distance` .. `tree_distance`; unloading starts at 1.25 times it. |
| `stream_lookahead_s` | 4 s | How far ahead along the camera's velocity cells load. |
| `world_memory_mb` | 512 | RAM for stored cells; past it the oldest go to disk. |
| `live_entity_budget` | 60,000 | Past it the live radius shrinks. |
| `stream_apply_per_frame` | 20,000 | Most entities brought live per frame. |

All are machine settings (kept with the quality settings, not in saves).

## Measured

Headless on lavapipe (software Vulkan, 4 cores), `--preset low --set tree_distance=600` (so the live radius is
600 m), 50,000 cubes spread over 20 x 20 km, the camera flown across in 1.5 km hops (13 stops). CPU per frame is
the simulation step (`step`, wall time per frame) plus building the frame (`profile`'s `cpu_frame_build_ms`).

| | main (all 50,000 live) | world streaming |
| --- | --- | --- |
| live entities | 50,000 | 212 to 257 (49,750 stored in 7,000 cells) |
| CPU per frame, mean over the flight | 27.0 ms (sim 8.7 + build 18.2) | 1.8 ms (sim 0.24 + build 1.6) |
| of which world streaming | | 0.003 ms standing, 0.01 to 0.1 ms at 250 m/s (up to 0.46 ms right after a scene load) |
| RAM of stored cells | | 12.6 MB (about 250 bytes an entity) |
| fill: 10 `batch` calls of 5,000 spawns | refused past 20,000 (loaded as a scene) | 0.9 s |
| `save_game` / `load_game` | 0.8 s / 1.0 s, 33 MB | 0.7 s / 0.7 s, 16 MB |

A drive at 250 m/s (one `set_camera` and one `step` a frame) measured a look-ahead of about 1 km and at most 17
cells waiting at any moment, each arriving within the next half second. A far entity changed while unloaded
(`update_entity`) kept its change through `save_game`, `load_game` and a visit. With `world_memory_mb: 1`, 228
of 620 cells went to disk and came back on a visit; with `live_entity_budget: 100` the radius in use shrank from
600 m to one cell (256 m) and 91 entities stayed live.

## Limits and next steps

- Entities on another body than the camera's are all stored (you see them again when you land there).
- The renderer still draws at most the nearest 16,384 entities; streaming decides what is live, not what is
  drawn.
- Interiors (layers above 0), catch-up simulation and per-cell NPC populations are later phases.
