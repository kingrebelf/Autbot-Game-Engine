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
surface; layers 1 to 255 hold interiors (see Interiors). An entity belongs to the cell under its site position (`x`, `z`);
its height does not matter.

## What streams

| Entity | Streams? |
| --- | --- |
| static, no script (buildings, props, trees placed as entities, lamps) | yes |
| dynamic, asleep (a crate that has come to rest) | yes |
| dynamic, moving | no, until it rests |
| has a script (`init` / `update`) | no: a script expects to run every frame |
| an NPC with a behaviour (`spawn_npc`, `npc_behave`) | no: it keeps walking its schedule |
| a child (`parent` set), or an entity with live children | no: the family stays together |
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

When a cell's file cannot be read or written (a full disk, a file deleted from outside), nothing is thrown away:
the cell stays in memory, or stays listed and is tried again every 5 seconds; entities meant for it stay live; the
console says so once a minute at most, and `world_stats.errors` lists the reasons. An entity record that cannot be
read costs only itself. Folders left in `cache/world` by engines that crashed are removed at the next start.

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
approach the 1 GB limit (some three million entities).

A save is refused, and the old file kept, when a stored cell cannot be read back: a save without it would lose it.
Buildings that the distance tiers hide behind a block's proxy are saved visible. When a scene is loaded, an entity
that cannot be read is skipped with a warning, and ids that are missing, double or above 2^31 are given anew.

## Lifecycles: what happens while you are away

"If you damage a storefront, leave town and return three days later, the game should know what happened to that
storefront." An entity can carry a **lifecycle** (`Entity::lifecycle`, saved with it): the state it is in, when it
entered that state on the simulation clock (`since`, in days of the home planet: `day + time_of_day / 24`), and
rules, inline or from a named preset:

```json
"lifecycle": {"preset": "storefront", "state": "damaged", "since": 12.4}
"lifecycle": {"state": "damaged", "since": 12.4, "rules": [
  {"from": "damaged", "to": "boarded", "after_days": 0.5, "set": {"color": [0.42, 0.3, 0.17], "tags_add": ["boarded"]}},
  {"from": "boarded", "to": "repairing", "after_days": 2, "chance": 0.8},
  {"from": "repairing", "to": "intact", "after_days": 3, "set": {"restore": true}}]}
```

A rule fires `after_days` after the entity entered its `from` state. `chance` (default 1) is rolled once per entry
into that state; when it fails, the next rule from the same state (by `after_days`) is tried, and when all fail the
entity stays. `set` changes the entity: `color`, `emissive`, `mesh`, `scale`, `scale_factor` (times the original
scale), `tags_add`, `tags_remove`, `data` (keys merged, null removes), `restore` (the look it had when the lifecycle
was set) and `remove` (towed away, swept up). A preset's `states` say what entering each state changes.

Presets live in `rules/lifecycle.json` (`lifecycle_presets` lists them): `storefront` (damaged, boarded up half a
day later, repairs from two days after that, intact three days later), `house` (patched within a day or two, or
boarded for a week), `vehicle_wreck` (towed within six hours, or rusting for two days first), `litter` and `debris`
(swept up), `crop` (sown, growing, ripe, harvested or rotten, sown again). A game adds its own, or replaces one, with
a `rules/lifecycle.json` in its working directory or next to the executable.

**The state at a time is a pure function** of the lifecycle, the entity id and the time: every transition happens at
exactly `since + after_days`, and each roll is a hash of (seed, id, the time the state was entered, rule). So it
makes no difference whether you watched or came back later. The same function is applied three ways:

- **Live entities**, a few times a second and at once when the clock jumps (`catchup::tick_live`: one pass over the
  live list skipping entities without a lifecycle). Each transition raises `lifecycle_changed {id, from, to,
  at_day, removed}`.
- **A cell coming back** is caught up before its entities join the live list (below), with one `cell_caught_up
  {cell, elapsed_days, changed, removed, transitions}` event.
- **Reading an unloaded entity**: `get_entity` reports the state it is in now, computed on a copy
  (`lifecycle_caught_up` lists what happened since it was last seen); the store is not touched.

![A storefront just damaged (day 0.5)](images/persistence_damaged.jpg)
![The same storefront when the camera comes back from 3 km away three days later: repairs under way (yellow, tagged scaffolding), the litter beside it swept up](images/persistence_3_days_later.jpg)

Measured headless on lavapipe: a storefront damaged at day 0.5, the camera flown 3 km away (its cell unloaded),
`skip_time {days: 3}`. While away, `get_entity` reported `repairing` since day 3.0 (boarded at 1.0) computed on
read; on return the cell came back with `cell_caught_up {elapsed_days: 3.0, changed: 2, removed: [the litter]}` and
the storefront was `repairing`; three more days, watched, and it was `intact` again at day 6.0 in its own colour.
Saved while away at day 8 after a visit at 6.5, loaded, and visited: the cell reported `elapsed_days: 1.5`.

Tools: `set_lifecycle {id | ids | filter, preset | rules, states?, state?, since?, seed?, clear?}`,
`lifecycle_presets`, `damage_entity {id | ids | filter, state?, preset?, cause?}` (puts entities in their damaged
state now; obeys the destruction profile's `causes`, so the `static` profile refuses), and `skip_time {days, hours}`
(moves the clock on at once; the sky, orbits and seasons follow). Unit tests check that a storefront ticked every
simulated minute for ten days, with store round trips on the way, ends exactly as one caught up once.

## Catch-up simulation

There is no frame-by-frame simulation of far districts, on purpose: it would cost what the near ones cost. When a
cell comes back, `world::on_cell_load(engine, cell, elapsed_days, &mut entities)` runs every **catch-up hook** with
the days since the cell was last live (`None` the first time) and its entities, which a hook may change, add to or
remove from before anyone sees them. Lifecycles are the built-in hook. Other systems register their own:

```rust
crate::world::catchup::register(engine, "traffic", Box::new(|e, load| {
    // load.cell, load.elapsed_days, load.now_days, load.entities
}));
```

`world_stats` lists the hooks (`catch_up_hooks`) and the last loads with their elapsed days. A cell's last visit is
saved (the `world` section) and restored on load, after the far entities have been put away, so a cell visited
before a save and loaded from it is caught up on the days since it was really last seen.

Tree regrowth (destruction.rs) needs no hook: its records are global, each a time stamp compared with the clock on
every sweep, so a felled tree grows back on time whether its cell is live or not.

## Interiors

An entity with `interior` set (the name or id of its building) belongs to an **interior layer**: the cell with the
face, i and j of the surface cell it stands in and a layer from 1 to 255 picked from the building's name (a stable
hash), so each building's interior is, nearly always, a cell of its own (`body:<layer>:face:i:j`); two buildings
whose names share a layer in one surface cell simply load together. Interior cells are live only when the camera is
within `interior_radius` (80 m) of a box round the interior parts seen in the cell (so it is the building that
counts, not the 256 m cell), whatever the surface radius; they unload at 1.25 times it. Inside the building the
distance is 0. Which interiors are wanted is one box test per known interior each time the wanted set is worked
out (about every 20 m of camera travel), microseconds for thousands.

`plan_building {build: true}` gives the rooms, inner walls, floors, furniture, lights and stairs `interior: <name>`;
the exterior walls, their windows and the roof stay on the surface, so the building is seen from afar
(`stream_interior: false` turns this off). Any entity can be made interior with `spawn_entity {interior: "inn"}` or
`update_entity`. Towns from `plan_settlement` draw each building as one kit mesh with no interior, so their live
count does not change.

![The clinic next to the camera has its rooms and furniture; the one 80 m away is a shell (interior_radius 30 here)](images/persistence_interiors.jpg)

Measured headless on lavapipe (stream radius 600 m, `interior_radius` 80 m): five two-storey clinics from
`plan_building {build: true}` 150 m apart, 335 entities each (256 interior parts, 79 for the shell).

| camera | `stream_interior: false` | `stream_interior: true` |
| --- | --- | --- |
| at the first clinic | 1,675 live | 651 live (5 shells + 1 interior), 1,024 stored |
| at the middle clinic | 1,675 live | 651 live |
| 3 km away | 0 live, 1,675 stored | 0 live, 1,675 stored |

Towns from `plan_settlement` draw each building as one kit mesh without an interior, so their live count is the
same before and after.

**Models of town parts** follow the same rule. A part carries the recipe it is made from (`data.kit`), so its mesh is on
the graphics card only while something near the camera uses it (`src/townmesh.rs`). It is made on another core when the
part comes into view and drawn a few frames later; before the buffers would have to grow, meshes nobody uses give their
place back. The far districts of a big city cost no video memory.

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
| `interior_radius` | 80 m | Interiors are live only this close to their building; they unload at 1.25 times it. |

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
- Per-cell NPC populations are another thread's work; they plug in as a catch-up hook.
- `query_entities {include_unloaded: true}` returns stored entities as stored (only `get_entity` computes
  lifecycles on read).
- Interior boxes only grow: an interior moved far away leaves its old box behind until the next scene load (it
  then loads a little early, never late).
