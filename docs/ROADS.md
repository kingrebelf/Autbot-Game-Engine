# Roads: the lane-level road network

The architect lays roads over the land and navigation finds its way along them. The road network turns those
centrelines into infrastructure that traffic can drive: lanes by direction, junctions with a connector lane for every
allowed turn, signs and traffic signals, pedestrian crossings and sidewalks, kerbside and lot parking, motorway ramps,
closures, traffic density and lane-level routing. It is built in one call, edited a junction at a time, drawn as road
paint and signal heads, and saved with scenes.

The code is in `src/roadnet/`. The traffic AI reads it through the types and queries in `src/roadnet/mod.rs`.

## One call

    plan_settlement {describe: "a modern North American town", build: true, name: "town"}
    road_network_build {settlement: "town"}                       # roads, car parks and era come from the plan
    road_network_build {roads: [{points: [[-300, 0], [300, 0]], class: "main"},
                                {points: [[0, -300], [0, 300]], class: "street"}]}
    road_network_build {from_nav: true}                           # the vehicle roads already given to nav_add
    road_network_info {}                                          # counts
    road_network_info {junction: 12}                              # legs, connectors, signal plan, banned turns
    road_network_check {}
    route_vehicle {from: [-250, 3], to: [0, 250]}
    route_vehicle {to: [0, 250], emergency: true, show: true}

`road_network_build` replaces the network of the body the player is on, draws markings and signal heads, and hands
navigation the roads and sidewalks. Every tool and parameter is in [tools-reference.md](tools-reference.md) under
"roads".

## Where roads come from

| Source | How |
|---|---|
| An architect plan | `settlement: "<name>"`. Each plan road keeps its class, lane count and width; bridges and tunnels come with it. Car parks become lots. The era picks the rules: a medieval plan gets no signals, no signs and no parking. Each road keeps the `year` of its place, so one network can join a medieval village and a modern town and only the town gets lights, crossings, paint and parking. Road ends that stop at a market square are carried on to the square's centre so the square becomes a junction. |
| Polylines | `roads: [{points, class, lanes, lanes_forward, lanes_backward, oneway, width, speed_kmh, sidewalk_m, parking, name, surface, bridges, tunnels}]`. Points are `[x, z]` (draped on the ground) or `[x, y, z]`. `bridges` and `tunnels` are `[[from_m, to_m], ...]` along the road. |
| Navigation | `from_nav: true` takes the vehicle roads given to `nav_add` (footpaths stay with navigation). |

Junctions are found where road ends meet (within half a road's width), where an end touches another road (a T), and
where two roads cross at the same level. Roads that cross more than 3.5 m apart in height, or where one of them is on
a bridge or in a tunnel, pass over each other without a junction. Roads are then cut at their junctions, so every road
in the network runs from one junction (`a`) to another (`b`).

For settlement roads, the planner extends a short street along its heading to the first road
ahead, up to 15 m beyond that road's edge. Buildings and grade separations block the extension.
Grading, terrain edits, pavement and lanes all follow the extended centreline. The asphalt continues through
the opening. Kerbs turn around the corners and the sidewalk and verge stop at the mouth.
A T keeps the far sidewalk intact. A crossroads opens both sides of each road.

## How the architect grades a road

`plan_road`, `plan_settlement` and `plan_city` fit a smooth centreline to the land. The planner measures distance
around bends and limits the rise between samples. Streets allow up to 8% grade and highways up to 6%. A
stricter class limit still applies. Averaging over 32 m on a typical street and 72 m on a highway rounds crests
and dips. At those limits the grade can change by at most 0.5 and 0.17 percentage points per metre respectively.
At-grade crossings and T-junctions in the same plan share a level surface. Closely spaced junctions can make
a whole block level. Bridge decks keep clearance over water.

With `build: true`, the architect cuts high ground and fills hollows under the pavement. The road drops 2 cm
per metre from the crown on each side, easing to level at junctions. Beyond the shoulder, the banks blend
back into the hillside. Deeper cuts and higher fills get wider banks. Bridge spans stay open. The terrain edits
are saved with the scene. To remove a standalone road and its earthworks, pass the returned `built.plan` name
to `clear_settlement`.

`road_network_build` uses the finished heights from an architect plan. Supplying your own polylines to that
tool builds lanes and markings only and leaves terrain unchanged.

## Road classes

The class sets the cross-section and the speed. Anything given on the road wins.

| Class | Rank | Lanes each way | Lane width | Speed | Sidewalks | Kerbside parking |
|---|---|---|---|---|---|---|
| `motorway` | 5 | 3, divided | 3.75 m | 110 km/h | none | no |
| `highway` | 4 | 2, divided | 3.65 m | 100 km/h | none | no |
| `avenue` | 3 | 2, divided | 3.3 m | 50 km/h | 2.5 m | no |
| `main` | 3 | 1 | 3.5 m | 50 km/h | 2 m | where the shoulders leave 2 m |
| `street` | 2 | 1 | 3 m | 40 km/h | 1.8 m | 2.2 m strips each side |
| `lane` | 1 | 1, unmarked | 2.25 m | 25 km/h | none | no |
| `track` | 0 | 1, unmarked | 1.6 m | 20 km/h | none | no |
| `path` | 0 | people only | - | - | 1.8 m | no |

Architect and navigation names map onto these (`road` and `high_street` are main roads, `boulevard` an avenue,
`alley` a lane, `trail` a path, and so on). A road's given width wins: lanes narrow (to no less than 2.5 m) and the
shoulders, median and parking strips take what is left.

## Lanes

Lanes are polylines in their direction of travel with cumulative distance `s` from their start. Right-hand traffic by
default; `left_hand: true` mirrors everything. Lane index 0 is the kerb lane (the slow lane); higher indices are
towards the centre line. Each lane knows its neighbours in the same direction (`left`, `right`), the opposing lane,
whether overtaking across the centre line is allowed (two-lane streets and roads without sidewalks; these get a broken
centre line), its
speed limit, its stop line, the bridges and tunnels along it, and its successor and predecessor connectors.

## Junctions

A junction has a polygon (where the carriageways overlap), a leg per road with the trim (how far the road is cut back
so the turns fit), and a connector lane for every movement allowed from each approach lane: `Straight`, `Left`,
`Right`, `UTurn`, plus `Merge` and `Diverge` on ramps. Most connectors are Bezier curves. One that would leave the
paving goes straight on to the corner first and turns there on an arc. Where a sharp turn would
double back, two circular arcs meet a straight tangent. Speed comes from curvature
(v = sqrt(a r) for the tightest radius r, a = 2.5 m/s², between 3 and 40 m/s).

Turns are mapped lane by lane: left turns from the inner lanes, right turns from the kerb lane, straight on from the
rest, so turns from one approach do not cross. U-turns are banned except at dead ends (where traffic turns round).
`set_turn_rule {junction, from_road, to_road, allow}` bans or allows every movement between two roads; rules survive
rebuilds and are saved.

Every pair of connectors that cross, merge or diverge is a conflict, with the point, the distance along each, and who
yields. Each connector has a priority: higher on the major road (and on signalled and all-way-stop approaches),
plus 2 for straight on and 1 for the near-side turn. The lower priority yields; between equals, priority to the right
(to the left in left-hand traffic). On a roundabout the traffic already on the ring has priority.

### How a junction is controlled

| Junction | Control |
|---|---|
| One road (dead end) | none: traffic turns round |
| Two roads | a continuation, no junction control |
| Motorway or highway meeting lesser roads | interchange: ramps, grade separated |
| 5 or more legs (modern eras) | roundabout |
| Main road with main road, or main road with street in a town 4-way | signals |
| Main road with lesser road | stop on the lesser road (street), yield (lane) |
| Street with street, 4 legs, in a town | all-way stop |
| Street with street otherwise | yield on the lesser leg |
| Places before 1925, by each road's `year` (or `signals: false`) | none anywhere |

`create_intersection {x, z, control}` and `set_signal {junction, control}` override it.

### Motorway ramps

Where a motorway or highway meets a lesser road, the movements on and off it become ramps. An on-ramp joins the kerb
lane at the end of an acceleration lane (250 m on a motorway, 170 m on a highway, at most 60% of the lane), so the
connector's `to_s` is not 0. An off-ramp leaves from a deceleration lane of the same length before the junction. These
connectors are flagged `grade_separated`: the ramps are logical, there is no flyover geometry yet.

## Signals

Every signalled junction gets a plan:

- Opposite approaches pair into an axis. Each axis gets a leading protected-turn phase when its approaches have two or
  more lanes or are highways and the cars that turn have a lane of their own, then a through phase in which turns across traffic are permissive (they go when there is
  a gap) and people walk across the other axis.
- Junctions whose approaches don't pair (a 5-way, a skewed T) get split phasing, one approach at a time, plus an
  exclusive pedestrian phase.
- A safety pass demotes any protected movement that crosses another green to permissive; `signal_timing` lists any
  conflicting greens left (there should be none, and the tests check it).
- Greens follow Webster's method from the traffic density at the design hour (17:00). Yellow is 1 + v/6 seconds for
  the approach speed v in m/s, between 3 and 5 s. All-red is 1.5 s (2 s on big junctions).

`set_signal` changes anything: `mode: "actuated"` (with `min_green_s`, `max_green_s`, `gap_s`), `cycle_s`, `greens`
per phase, `offset_s`, `yellow_s`, `all_red_s`, `protected_turns`, `pedestrian_phase`, or `reset`. Settings survive
rebuilds and are saved. `set_signal {green_wave: {junctions: [4, 9, 17], speed_kmh: 50}}` gives a corridor one cycle
and offsets so that a platoon at that speed meets green at each.

Actuated signals rest on the main road and serve a side phase when it is called. Nothing in the engine calls them
yet: the traffic AI calls `detector_call(connector, t)` when a vehicle waits at a stop line.

Mid-block pelican crossings on main roads have their own small signals: green for traffic until someone presses.

## People: crossings and sidewalks

Streets, main roads and avenues get sidewalks on both sides (a path is all sidewalk). Each junction leg gets a crossing (a zebra, or signalled at
signal junctions) set back behind the stop line, and streets and main roads get a mid-block crossing every 180 m (signalled on main roads), in eras with signals. The sidewalks,
crossings and the corners that join them form a walking graph, which goes to navigation as footpaths named
`rn:walk:*`, so `find_path` and NPCs walk on sidewalks and cross at crossings. The roads go to navigation as
`rn:road:<id>`, replacing the vehicle roads they came from.

## Parking

- **Kerbside**: parallel bays 7 m long along streets and main roads with a parking strip, kept 8 m back from
  junctions, clear of crossings, bridges and tunnels, and clear of every lane of every road.
- **Lots**: `add_parking {x, z, width, depth, angle_deg, kind}` lays bays (perpendicular, or angled at 60 degrees)
  along aisles, clear of lanes and other bays, with an entry from the nearest lane. Architect car parks become lots.

Each space has a pose (position, heading), a size, the lane it is left from (with `s` along it) and an entry path
from that lane into the bay. `list_parking {x, z, radius, free_only}` lists them. Occupancy is saved with the scene.

## Closures and density

    close_road {road: 31, reason: "roadworks"}
    close_road {lane: {road: 31, lane: 0}, from_s: 3600, seconds: 1800}
    close_road {junction: 7, physical: true, reason: "crash"}
    reopen_road {id: 2}

A closure covers a lane, a road or a junction, now or in a time window. Routing and `next_connectors` respect it.
Emergency vehicles ignore closures that are not `physical`.

Traffic density is vehicles per hour per lane, per road class, as 24 hourly values (a two-peak day by default),
with a global scale and multipliers for circular areas: `set_traffic_density {class: "main", peak: 900}`,
`{area: {center: [0, 0], radius: 300, scale: 1.5}}`. Signal greens follow it.

## Routing

`route_vehicle {from, to, heading_deg, emergency, depart}` runs A* over lanes and connectors. Costs are travel
times: lane length at the speed limit, turns (2 s near side, 3 s across traffic, 10 s for a U-turn), stop signs 3 s,
all-way stops 4 s, give way 1 s, roundabouts 1.5 s, and at signals the real wait, read from the signal plan at the time
the car gets there. A lane change counts 20 m and 3 s. The reply lists the lanes, the steps (lane, lane change,
connector, with what controls it), the points, the length and time, and the signal wait.

Emergency mode drives 25% faster, may pass red lights (2 s each, counted in `red_lights_passed`), ignores closures that
are not physical, and goes round a physically closed lane on the opposing lane (contraflow).

## Editing

| Tool | What is rebuilt |
|---|---|
| `move_intersection {junction, x, z}` or `{by: [dx, dz]}` | the junction, its neighbours and the roads between them |
| `create_intersection {x, z}` | the road split there and its two ends |
| `add_road {from, to, via, class, ...}` | the two ends (a point on a road splits it) |
| `remove_road {road}` | its ends |
| `set_signal`, `set_turn_rule` | that junction |

Each rebuild redoes geometry, lanes, parking, connectors, conflicts, crossings, signals and links for just those
junctions and roads, then redraws their markings. The reply gives what was rebuilt and how long it took. Navigation
gets the whole set of `rn:` roads and walkways again each time.

## Drawing

Architect roads use distance along and across the road in metres. The seed and distance carry across mesh
boundaries, so the same stones, cracks, tar seals, patches and iron covers stay in place as you move. Old asphalt
shows more stone. Tyres leave darker, smoother tracks, and dirt gathers in gutters and on the kerb face.
Stones, stains and cracks are placed by the position in the world, so overlapping pieces of a junction show no seam.
Kerbed streets get manholes, valve covers and drain grates, and a concrete gutter pan in the Americas; the kit passes
this in the vertex alpha (1 = yellow centre line, 2 = kerbed). Lanes are painted at most 3.5 m wide, and what is left at
the side is for parking. Pavements follow the region: poured squares, six-metre bays, blocks or flags (the layer byte of
`M_PAVING`), and `M_COBBLE` is setts (layer 0) or river cobbles (1).
The shader uses the surface height for bump lighting and fades fine detail as it shrinks below a pixel.
Both lane stripes and separate paint meshes show fading and chips.

In rain the surface darkens and reflects more light. On level roads, water collects first in ruts, gutters and
other low spots. To compare the same view dry and soaked, set `wetness` to 0 and then 1 with `set_settings`.
Set it back to -1 to follow the [weather](RENDERING.md#wet-weather-and-puddles).

Road paint is drawn as decal meshes with their own material (`M_MARK` in shaders/entity.wgsl), on paved roads only:
lane lines (broken between lanes, solid for the last 25 m before a junction), centre lines (broken where overtaking
is allowed, otherwise double; yellow with `yellow_centre: true`, otherwise white), edge lines on main roads and up, stop lines and give-way triangles, turn arrows, zebra and signalled crossings, and bay ticks for kerbside
and lot parking. Each road's paint is one entity tagged `roadnet`; scenes keep the spec and rebuild the mesh on load.
Signal poles stand just behind the kerb on the corner sidewalk, or on the verge where there is no sidewalk.
On a skew approach the pole moves back from the stop line to clear the adjoining road.

## Checking

`road_network_check` reports:

- lanes with no way on, or that cannot be entered;
- one-way streets that end in a dead end;
- the largest strongly connected part of the lane graph (every lane in it can reach every other);
- connectors that kink sharply, and connectors from one approach that cross;
- conflicting signal greens;
- overlapping parking spaces;
- how many separate pieces the walking graph has;
- town streets that end in the open, without a turning place or a kerb round their end (`open_ends`), and roads that go on
  as one of another width without narrowing to it (`width_steps`);
- `clashes`: the faults that `plan_city` reports, for everything that is built, highways included
  (see [ARCHITECT.md](ARCHITECT.md)). A clean world has `clashes.count` 0.

Results for the seed 4 settlement tests on flat ground. All three have zero errors and no sharp turn warnings.

| Settlement | Roads | Junctions | Lanes | Connectors | Signals | Parking spaces | Largest connected part | Warnings |
|---|---|---|---|---|---|---|---|---|
| modern North American town, 8000 people | 464 | 342 | 1004 (85 km) | 2239 | 23 | 894 | 1002 of 1004 lanes | 1 |
| modern Western European city | 283 | 242 | 566 (31 km) | 1167 | 3 (+3 roundabouts) | 17,605 | 566 of 566 lanes | 0 |
| medieval village | 15 | 15 | 30 | 56 | 0 | 0 | 30 of 30 lanes | 0 |

## Saved with scenes

Scenes keep the network under `roads`, one network per body: road centrelines and cross-sections, junction positions,
control and signal overrides, turn rules, closures, density, lots and occupancy. Everything else is rebuilt on load.
A scene's `build` list may call `road_network_build`.

## For the traffic AI

The traffic AI itself (`traffic_start`, `src/traffic/`) is described in [TRAFFIC.md](TRAFFIC.md). It uses the
queries below.

`crate::roadnet::tools::with_network(engine, |net| ...)` runs code on the network of the body the engine is on.
The queries on `RoadNetwork` (src/roadnet/mod.rs):

| Query | Gives |
|---|---|
| `lane(id)`, `connector(id)`, `junction(id)`, `road(id)`, `crossing(id)`, `space(id)` | the element |
| `lanes_iter()`, `connectors_iter()`, ... | all of them |
| `lane_point(lane, s)` | position and direction `s` metres along a lane |
| `nearest_lane(p, heading)` | lane, `s` and distance; with a heading, only lanes going that way |
| `next_connectors(lane, t)` | the open connectors leaving a lane at time t |
| `signal_state(connector, t)` | `Green`, `Permissive` (go when clear), `Yellow`, `Red` or `Off` |
| `crossing_state(crossing, t)`, `crossing_vehicle_state(crossing, t)` | walk / don't walk, and what traffic sees |
| `connector.conflicts` | the connectors it crosses, where, and whether it yields |
| `lane.stop_line`, `connector.control`, `connector.priority` | where and how to stop |
| `lane_closed(lane, t, emergency)`, `connector_open(connector, t, emergency)` | closures |
| `density_on(road, hour)` | vehicles per hour per lane |
| `route(from, to, &RouteOptions)`, `route_points(p0, p1, heading, &opt)` | a lane-level route |
| `parking_near(p, r)`, `occupy(space, vehicle)`, `vacate(space)` | parking |
| `update_signals(t)`, `detector_call(connector, t)` | actuated signals (the engine advances them every 0.2 s) |
| `walk_graph()` | the pedestrian graph |

## Limits and what comes next

- The ramps at interchanges are logical (grade separated, no flyover geometry). Roundabouts are simple circular arcs.
- Kerbside parking only fits where a road's width leaves room for a parking lane; many architect streets have none.
- Signal heads show one state per approach; there are no pedestrian signal heads drawn yet.
- Paint follows the road surface with a small lift and is not corrected for the curve of the planet, so very long
  roads far from the site may show gaps.
- Navigation receives the whole set of road-network roads after every edit; only the network geometry is rebuilt
  incrementally.
- Two lanes in the test town remain outside the main connected part.
