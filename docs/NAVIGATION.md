# Navigation: pathfinding and NPCs

People, animals and vehicles find their way everywhere the engine has rules for: across open terrain and through
forest, around lakes and cliffs, along roads and through towns, in through a door, up the stairs and into a room.
Agents ask for a route in one call, or hand an NPC a behaviour (go there, wander, patrol, keep a daily schedule,
follow someone) and let it run.

## One call

    find_path {to: "tavern"}                                   # from the player, on foot
    find_path {from: 12, to: {building: "inn", room: "bedroom"}, profile: "elder"}
    find_path {to: [4200, -1300], profile: "horse", show: true}  # show drops markers along the route
    spawn_npc {count: 6, wander: 40}
    spawn_npc {name: "Mara", schedule: [[7, "Well"], [9, "Market"], [18, "The Grey Goose"], [22, "Miller's House/bedroom"]]}
    npc_behave {tag: "guard", patrol: [[0, 0], [80, 0], [80, 60]], pause: 4}
    npc_behave {id: 31, follow: "player", distance: 3}
    npc_state {}

Console: `npc spawn 5`, `npc wander 60`, `npc follow`, `npc goto Market`, `npc goto 120 -40`, `npc stop`.

Scripts: `npc_goto(id, x, z)`, `npc_goto_place(id, "tavern")`, `npc_wander(id, r)`, `npc_follow(id, target, d)`
(-1 = the player), `npc_patrol(id, [[x, z], ...])`, `npc_stop(id)`, `npc_state(id)`, and
`find_path(x0, z0, x1, z1)` which returns the waypoints.

`poll_events` reports `npc_departed`, `npc_arrived` and `npc_failed` (with the reason).

## Targets

Anywhere a place is wanted you can give:

| form | example |
|---|---|
| a point | `[x, z]`, `[x, y, z]` (y picks the floor inside buildings), `{x, z}` |
| latitude and longitude | `{lat: 12.5, lon: -40}` |
| an entity | `42` or `{entity: 42}` |
| the player | `"player"` |
| a named place | `"Market"`, `"tavern"` (a kind matches too), `"The Grey Goose/kitchen"` (a room) |
| a building or room | `{building: "inn"}` (just inside the front door), `{building: "inn", room: "bedroom", floor: 1}` |

## How a trip is planned

A trip is split into legs, and each leg uses the search that fits it. The reply lists the legs, for example
`["indoors", "terrain", "roads", "indoors"]`.

- **Indoors**: a portal graph. Rooms are rectangles; doors and stair ends are the nodes; inside one room you walk
  straight from door to door. Stairs cost their length plus the climb; elevators a wait; ladders only for
  profiles that climb. Locked doors are closed.
- **Terrain**: A* on a lattice whose step costs are travel times, sampled lazily from the procedural ground. Long
  trips search twice: a coarse lattice finds the corridor, then a fine lattice runs only inside it (a two-level
  hierarchy in the spirit of HPA*); if the coarse pass misses a narrow pass or bridge, the fine search runs on its
  own, and the search box widens when the way round lies outside it. The route is then string-pulled, so it runs
  straight wherever the straight line is no slower.
- **Roads**: A* on the road graph with speed limits and one-way streets, joined to the start and end by short
  off-road links. For trips over 300 m both the road route and the terrain route are tried and the faster wins.
  Road vehicles (`car`, `truck`) only use roads.

Step costs:

- **Slopes** follow Tobler's hiking function, v = 6 exp(-3.5 |grade + 0.05|) km/h (Tobler 1993), fastest on a
  slight downhill; each profile has a steepest slope it can take. Wheeled profiles slow with grade and stop at a
  maximum grade instead (roads are built to about 6-12 %).
- **Forest** multiplies the time by up to `forest_factor`; **off-road** by `offroad_factor`.
- **Water**: shallow water (up to `wade_depth`) slows wading; deeper water needs `swim` (at `swim_speed`), and
  boats need water at least `min_water` deep. Bridges carry roads over water.
- **Walls and obstacles**: building footprints block the ground except at their doors; entities with
  `collider: true` and obstacles you add are walked around.

## Profiles

`walker` (default), `runner`, `hiker`, `elder`, `child`, `soldier`, `deer`, `wolf`, `horse`, `cart`, `car`,
`truck`, `boat`, `swimmer`, `climber`, `drone`. Change any field: `profile: {preset: "walker", speed: 1.1,
max_slope_deg: 25, swim: true}`. Fields: `speed`, `tobler`, `max_slope_deg`, `forest_factor`, `offroad_factor`,
`road_speed`, `roads_only`, `wade_depth`, `swim`, `swim_speed`, `water_only`, `min_water`, `indoors`, `climb`,
`radius`.

## Feeding the navigation world

Navigation knows about roads, buildings, places and obstacles on each body. Settlement generators and agents add
them with `nav_add` (and the same JSON goes into saved scenes under `nav`):

    nav_add {
      roads: [{points: [[-900, 0], [0, 0], [900, -40]], kind: "road", name: "Mill Road"},
              {points: [[0, 0], [0, 300]], kind: "street", oneway: true}],
      buildings: [{
        id: "inn", name: "The Grey Goose", kind: "tavern",
        floors: [
          {level: 0,
           rooms: [{name: "hall", kind: "hall", rect: [20, -30, 24, -21]}, {name: "taproom", kind: "tavern", rect: [24, -30, 32, -21]}],
           doors: [{pos: [22, -21], width: 1.1, rooms: ["hall", "outside"]}, {pos: [24, -25], width: 1, rooms: ["hall", "taproom"]}],
           stairs: [{pos: [21.2, -29], to_pos: [21.2, -25], room: "hall", to_floor: 1, to_room: "landing"}]},
          {level: 1, rooms: [{name: "landing", rect: [20, -30, 24, -21]}, {name: "bedroom", kind: "bedroom", rect: [24, -30, 32, -21]}],
           doors: [{pos: [24, -27], width: 0.9, rooms: ["landing", "bedroom"]}]}]
      }],
      places: [{name: "Market", kind: "market", pos: [-10, 14]}]
    }

- **Roads** are polylines. `kind` sets width and speed limit (`motorway`, `highway`, `road`, `street`, `avenue`,
  `alley`, `lane`, `track`, `path`, `trail`, `footpath`, `bridge`, `corridor`, `rail`); `width` and `speed` (m/s)
  override. Points closer than half a road's width join, and an end that lands on another road splits it into a
  junction. `path`, `trail` and `footpath` are for people only.
- **Buildings**: a footprint alone makes a one-room building with a door in the south wall. With floors, the
  footprint defaults to the bounds of the rooms. Floor heights default to 3.2 m per level above the ground at the
  building. Every building and room becomes a named place (`"The Grey Goose"`, `"The Grey Goose/bedroom"`).
- `nav_info` lists what is known; `nav_clear {what}` removes it.
- The lane-level road network (`road_network_build`, [ROADS.md](ROADS.md)) feeds navigation too: its roads replace
  the vehicle roads they came from (named `rn:road:<id>`), and its sidewalks, corners and pedestrian crossings are
  added as footpaths (`rn:walk:*`), so people walk on the sidewalks and cross at crossings. For a vehicle's route
  lane by lane, with signals, turns and closures, use `route_vehicle`.

## NPCs

Any entity can be an NPC: `npc_behave` takes it over (it keeps its mesh, colour and scripts; navigation sets its
position and facing). `spawn_npc` makes simple stand-ins sized for the profile, or uses your `.glb`. NPCs step
aside for each other, re-plan when they get stuck, and plan at most three routes a frame so crowds do not stall
the game.

Avoidance is predictive: each frame every NPC's heading is compared with everyone near it, and with things that
move but do not give way (the player on foot, vehicles, dynamic objects that are moving). Anyone who will pass
closer than the two radii plus 0.35 m within the next 3 seconds is pushed sideways now, harder the sooner and the
closer, so two people walking at each other pass on opposite sides, and someone standing in the road steps off it
when a car comes (harder the faster it comes). NPCs that are standing still step aside too. Close neighbours are
still kept apart by separation.

NPCs turn at up to 400 degrees a second instead of snapping round at a corner, and character models (which face
+z) face the way they walk.

### Crowds on pavements

Residents of towns ([POPULATION.md](POPULATION.md)) do not use the general planner. `nav/walk.rs` builds a graph of the
town's pavements on another thread whenever roads or buildings change: sidewalks, corners round each junction,
marked crossings (with their signals) and, at a price, crossings where nothing is marked. A route is an A* over
that graph, joined to the doors at both ends by lines that go round buildings; routes are cached. `nav/crowd.rs` moves the
walkers:

- each at their own speed, with limits on acceleration and turning, slowing for corners and into the end;
- to the right of the line they follow, as far as walls and the kerb allow;
- behind slower people, or past them on the freer side; to the right of those coming the other way;
- stopping at the kerb for the lights, or for cars that would reach the crossing first;
- level with the friend they walk with, who waits if they fall behind;
- pushing through when they have got nowhere for three seconds, so no knot lasts.

Neighbours come from a spatial hash with reused buffers. `npc_behave` on a resident's entity takes it over from the
population until the behaviour is removed.

Behaviours (`behaviour: {type, ...}` in full form):

| type | does |
|---|---|
| `go_to {target}` | walks there and stops |
| `wander {center, radius, pause: [min, max]}` | picks random spots, pauses between them |
| `patrol {points, looped, pause}` | walks between targets in order |
| `schedule {entries: [[hour, target], ...]}` | at each hour (the simulation clock), sets off for that target; after midnight the last entry of the day still holds |
| `follow {target, distance}` | keeps within `distance` of the player or an entity |
| `idle` | stands still |

## Limits and what comes next

- Interiors use rectangular rooms; furniture inside a room is not an obstacle yet.
- Very long trips (tens of kilometres) cost a few hundred milliseconds; NPCs on such trips should use roads.
