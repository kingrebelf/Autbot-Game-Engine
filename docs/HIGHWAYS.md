# Highways: the roads between places

Towns, cities, ports and lone crossroads joined by a whole network of roads in one call. The planner decides which
places are joined, by how many roads and of what kind, finds each road's way over the land, shapes it so that a car can
be driven (and raced) along it, builds the earthworks, bridges and junctions, and puts up what stands beside real
roads. All of it follows from the places, their era and region, and the land. Nothing is placed by hand.

The code is in `src/architect/highways/`; the kinds of road, the eras and the regions are data in
`rules/architect/highways.json`. Streets inside a town are the town planner's ([ARCHITECT.md](ARCHITECT.md)), lanes and
signals are the road network's ([ROADS.md](ROADS.md)).

| | |
| --- | --- |
| ![A concrete motorway from the ground](images/highways/motorway.jpg) | ![The same motorway from the air, between a wood and a marsh](images/highways/motorway_air.jpg) |
| ![A winding road with a car on it](images/highways/country_road.jpg) | ![A road crossing a river plain on a bank, with bridges](images/highways/river_plain.jpg) |
| ![A two-lane concrete road between two towns](images/highways/concrete_road.jpg) | ![Four towns joined by main roads, second roads, a winding road and lanes](images/highways/network_map.jpg) |
| ![Cities and main roads planned for a whole planet](images/highways/planet_map.jpg) | |

## One call

    plan_highways {build: true}                                    # join everything that is planned, as fits it
    plan_highways {build: true, describe: "old winding mountain roads for racing"}
    plan_highways {build: true, kind: "gravel", wear: 0.7, guardrails: 0.3}
    plan_highways {places: [[0, 0], {pos: [4000, 900], population: 20000}, "harbour"], era: "ancient", region: "mediterranean", build: true}
    get_highways {near: [120, -300]}                               # the nearest roads, and where to put a car on them
    clear_settlement {name: "highways"}                            # take it all out again

With `build`, the lane network and navigation are made as well (`road_network_build {highways: "highways"}`), over the
new roads and the streets of every town they join, so `traffic` and `route_vehicle` work at once. Planning again under
the same name replaces the network. A scene's `build` list may call these tools.

What an agent leaves out is decided from what is there: the era and region most of the people live in, the kind of each
road by its traffic, the number of ways, the surfaces, how worn they are, where barriers stand.

`year` and `technology` work as everywhere ([the `technology` tool](tools-reference.md#technology)): without them the world's own sliders
count where they fit the places. There is no asphalt before technology 6.2 (about 1920) and there are no motorways before 6.8.

## A whole planet

    plan_world {map: true}                 # cities and the roads between them, for the planet you are on
    build_world_area {}                    # build the towns, villages and roads round the player
    build_world_area {city: "Harton", radius_km: 6}

`plan_world` looks at the planet from 40,000 points. Cities stand on low, level, watered land that people can live on,
by coasts and rivers first; a few are big and most are small. Roads take the easiest way over the land between
neighbours and share what is already there; ferries join what only the sea divides. World maps (`make_map {kind:
"world"}`) show the result. It is a plan: it costs nothing until a part of it is built.

`build_world_area` builds one part: the city that belongs there, towns and villages between (the same ones every time,
from wherever you look), and the roads that join them. The planet's main roads run on past the edge of the area. What
already stands is kept and joined. Areas are built when asked for, not by themselves as the player walks.

## How it decides

1. **Links.** Two places are joined when no third lies between them (a beta skeleton: `network.beta`, lower is denser).
   Trips between every pair by a gravity model are sent along the quickest links, and busy links draw more.
2. **Kinds.** What a link then carries decides what it is built as, by the era's ladder below. Busy links get other ways
   beside the main one: the winding road over the hill, the old road, a gravel way (`ways`).
3. **Ways over the land.** A least-cost search weighs length, climb, bends, water, and what is in the way, coarse first
   and then fine. Main roads cut through; scenic roads follow the slope and take hairpins where it is steep.
4. **Shape.** Bends open and close gradually and are never tighter than the design speed allows (`R = v² / 127(e + f)`),
   except hairpins and the last metres before a junction. Bends are banked up to 7.5 %. Climbs, crests and dips keep to
   limits by speed, so a car at the design speed stays on its wheels.
5. **Meeting.** A road that would run beside another joins it. Equals cross on the level; motorways never do: roads go
   over or under and join by slip roads. Side roads lie in the plane of the road they join, and their mouths flare.
6. **The rest of the land.** In regions that were surveyed in squares (North America above all) section-line roads fill
   the open country; elsewhere lanes run between farms and roads.

| Era | Ladder, the busiest first | Other ways |
|---|---|---|
| prehistoric | `drove` | `drove` |
| ancient | `via`, `via_gravel`, `cart_road` | `cart_road`, `via_gravel` |
| medieval | `kings_road`, `cart_road`, `drove` | `cart_road`, `drove` |
| early_modern | `chaussee`, `kings_road`, `cart_road` | `kings_road`, `cart_road` |
| industrial | `setts_road`, `turnpike`, `gravel`, `dirt` | `turnpike`, `gravel` |
| modern | `motorway`, `expressway`, `highway`, `secondary`, `byroad`, `gravel` | `scenic`, `secondary`, `byroad`, `gravel` |
| near_future | `motorway`, `expressway`, `highway`, `secondary`, `byroad` | `scenic`, `secondary`, `gravel` |
| far_future | `guideway`, `transit_way` | `scenic`, `transit_way` |

| Kind | Name | Lanes | Width | Design speed | Steepest | Surfaces |
|---|---|---|---|---|---|---|
| `motorway` | Motorway | 4 | 24.2 m | 120 km/h | 5 % | asphalt, concrete |
| `expressway` | Dual carriageway | 4 | 20.0 m | 100 km/h | 6 % | asphalt, concrete |
| `truck_road` | Dual carriageway | 4 | 19.2 m | 70 km/h | 5 % | asphalt, concrete |
| `highway` | Highway | 2 | 10.4 m | 85 km/h | 7 % | asphalt, concrete |
| `secondary` | Secondary highway | 2 | 8.2 m | 65 km/h | 8 % | asphalt |
| `scenic` | Winding road | 2 | 7.4 m | 50 km/h | 9 % | asphalt |
| `county` | Section-line road | 2 | 8.2 m | 80 km/h | 9 % | asphalt, gravel |
| `byroad` | Country lane | unmarked | 5.0 m | 40 km/h | 11 % | asphalt |
| `gravel` | Gravel road | unmarked | 5.6 m | 45 km/h | 11 % | gravel |
| `dirt` | Dirt road | unmarked | 3.4 m | 25 km/h | 14 % | dirt |
| `via` | Roman road | unmarked | 6.0 m | 30 km/h | 11 % | stone_paving |
| `via_gravel` | Roman gravel road | unmarked | 4.4 m | 25 km/h | 13 % | gravel |
| `kings_road` | High road | unmarked | 6.5 m | 25 km/h | 12 % | gravel, cobbles |
| `cart_road` | Cart road | unmarked | 4.0 m | 20 km/h | 13 % | dirt |
| `drove` | Packhorse way | unmarked | 2.8 m | 15 km/h | 18 % | dirt |
| `chaussee` | Chaussee | unmarked | 8.0 m | 40 km/h | 8 % | cobbles |
| `turnpike` | Turnpike | unmarked | 7.0 m | 35 km/h | 9 % | gravel |
| `setts_road` | Setted main road | unmarked | 8.0 m | 45 km/h | 8 % | setts |
| `guideway` | Guideway | 4 | 18.0 m | 160 km/h | 6 % | composite |
| `transit_way` | Transit way | 2 | 9.0 m | 90 km/h | 7 % | composite |

## Freight

A port, airport or works that is planned as a site gives its trucks a day and its gates. Its trucks go mostly to the
biggest place within reach. A road with 400 trucks a day or more climbs at most 5 % and has no hairpins; from 3,000 a
day it has two lanes each way, all the way to the gate. Plain roads that a site laid for itself are replaced. Where the
network leads from a site to no town (the land is too steep for that kind of road), the site gets a plain road of its
own back, at most 8 % steep; the answer lists it under `own_roads`.

## Beside the road

- **Barriers** stand where a car leaving the road would come to harm: a drop or steep bank (sooner on faster roads and
  on the outside of bends), water, bridge ends, and motorway middles. The type follows the kind, region and era: steel
  W-beam, concrete, timber, stone walls, guard stones, or none on a cart track. `guardrails: 0.3` leaves most out.
- **Signs**: speed limits, stop and give-way signs at mouths, chevrons and advance signs at bends that need a
  lower speed, direction signs with the names of the places, milestones on Roman roads. Signs and poles are
  of the time of the older place a road joins, unless you ask for an `era` or `year`. They face the traffic and stand
  on the right side for the region.
- Delineator posts, pole lines with their wires, hedges and field walls, avenue trees.

## Surfaces and age

`asphalt`, `concrete` (slabs with joints), `gravel`, `dirt`, `cobbles`, `setts` and `stone_paving` (Roman). `wear` runs from 0 (new) to 1
(broken up): paint fades, cracks and patches come, then potholes, crumbled edges and grass in the joints. Without it, wealth and
region decide, busy roads are kept better than quiet ones, and every road has its own.

## Driving on it

Cars drive on the drawn surface, banking included. Bridges are a layer of their own: a car, a walker or
traffic passes under an overpass or over it according to where it is.

Slip roads join and leave motorways in a lane that runs into the carriageway. `get_highways {near}` gives the spot and heading for a start line.

## Limits

- There are no tunnels: the terrain is a height field. Deep cuttings and viaducts take their place.
- Interchanges are diamonds. Roundabouts are not laid between towns.
- Building many kilometres takes thousands of terrain edits (of 262,144 in a world): about 60 a kilometre. `max_km`
  (200) stops the planner before that is a worry.
- A road is planned round the places that exist. After building another town, call `plan_highways` again.

## Tests

`cargo test --release highways::` checks whole networks: every town reached, bends and climbs within what the kind allows,
bridges clear of what they cross, no ground showing through a road, barriers, freight corridors, the same
seed giving the same roads, and a planet's cities. `tools/archlab` draws a network in seconds without the engine:
`archlab highways '{"places": [...], "map": "map.png", "shots": [...]}'`.
