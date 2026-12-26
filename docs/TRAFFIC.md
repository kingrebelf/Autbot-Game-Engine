# Traffic: cars that drive the road network

The traffic AI fills a body's [road network](ROADS.md) with procedural cars (sedans, estates, hatchbacks, SUVs, pickups and vans in varied
paint) that drive it like people do. Every driver has a personality. It follows the car ahead, changes lane and
overtakes, obeys signals, signs and give-way rules, keeps junctions clear, stops for people, parks, pulls over for
emergency vehicles and reacts to crashes. Cars far from the camera are only data and cost well under a microsecond
each. Cars near the camera get a real body through the vehicle fleet API ([VEHICLES.md](VEHICLES.md)).

The code is in `src/traffic/`. The simulation (`TrafficSim`) is plain data over a `RoadNetwork` and needs no engine,
mod or GPU, so the tests drive it directly.

## By itself

Where the planner has built a town or city, traffic starts by itself ([POPULATION.md](POPULATION.md#a-city-comes-alive-by-itself)).
The calls below are for a road network of your own, or to change what is there.

## One call

    plan_settlement {describe: "a modern North American town", build: true, name: "town"}
    road_network_build {settlement: "town"}
    traffic_start {}                                   # the whole network, density from its profiles
    traffic_start {center: [0, 0], radius: 600, density: 2, max_cars: 300, seed: 3}
    traffic_state {}                                   # counts, levels, speeds, congestion, violations, ms
    traffic_car {}                                     # what the car nearest the player is doing and why
    set_traffic {density: 0.5, hour: 8}
    dispatch_emergency {to: [120, -40]}
    traffic_incident {at: [50, 10], seconds: 120}
    traffic_stop {}

Console: `traffic start [max_cars] [density]`, `traffic stop`, `traffic` / `traffic state`,
`traffic density <x>`, `traffic emergency`, `traffic car [id]`. The old test loop of fleet cars round the player
is now called `trafficloop [n] [kind]`.

Every parameter is in [tools-reference.md](tools-reference.md) under "traffic".

## Towns of other times

Every road knows the year of the place it belongs to. Streets from before 1912 get no cars, no parked cars and no buses,
even when a modern town stands in the same world: drivers plan their way round them. From 1912 a street has a tenth of
today's traffic, which grows to all of it by 1960. `any_year: true` in `traffic_start` or `set_traffic` lifts this, and
emergency vehicles you send with `dispatch_emergency` go anywhere.

## How many cars

The target number of cars on the road is the sum, over the lanes in the area, of the network's
`density_on(road, hour)` (vehicles per hour per lane by road class and hour) turned into cars per lane-km at the
road's speed. This is multiplied by `density` and capped by `max_cars` (default 2000). The default profiles peak
at 900 vehicles per hour per lane on main roads, 320 on streets and 80 on lanes (8:00 and 17:00), so a modern town
of 8000 asks for about 800 cars on its roads at rush hour at density 1 (before, 650/220/50 and a cap of 200 cars
left such a town at a quarter of that, which looked empty on camera). The hour follows the game clock unless
`hour` is set. `parked_share` of the area's parking spaces start with a car in them.

`traffic_start` places the whole target at once: each lane gets its share spread along it at least 12 m apart, and
what a short lane cannot hold carries over to the next lanes. (Before, random places that fell too close together
were dropped, so a town that asked for 825 cars started with 338 and took about three minutes of respawning, at most
8 cars a second, to fill up: the first look was always thin.) A town of 8000 has about 140 lane-km of roads, so even
800 cars is one car per 170 m of lane on average; it looks busy on the main roads, while the quiet residential lanes
stay quiet. `density: 2` or 3 makes a congested rush hour.

Each car gets a trip. A share of trips (`parking_trips`) ends in a reserved parking space: the car parks, waits a
while, then leaves and starts a new trip. The other trips end at a random place on the road, and the car starts a new
trip from there. With `respawn`, cars are spawned at free places on the road (never on top of another car or in the
middle of a junction) until the target is met. When the density drops, cars that finish their trips are removed.

### Big cities

A city of 300,000 has more than 600 km of lanes. Two thousand cars spread over it would be one every 300 m. In a network
of more than 120 km of lanes the cars are therefore kept within `window` (1200 m) of the camera, at the density those
streets ask for. As the camera moves on, the streets it comes to are filled at the edge of the window, 24 lanes a step,
and the cars left behind go. After a jump across the city the new place is full within a second or two.

How busy a district is follows from who lives and works there: `road_network_build` of a city gives each district a
density area, the square root of its people a square kilometre against 8,000 (half its jobs count), from 0.6 in the
outskirts to 3 in the densest centres. `road_network_info` lists them as `density_areas`.

There, trips are not planned over the whole network (5 ms a car). A car goes on from junction to junction the way traffic
divides, more of it straight on and to the busier streets, for one to two and a half kilometres, or until it comes past
a free parking space it takes. Buses and emergency vehicles still take the best way.

## Driving

| Part | File | What it does |
|---|---|---|
| Car following | `idm.rs` | Intelligent Driver Model: desired speed, time headway, standstill gap, comfortable acceleration and braking, with an emergency limit of 9 m/s². The leader is searched along the car's path ahead: lane, connector, next lane and the cars merging into the same connector. |
| Desired speed | `driver.rs` | The lane's limit × the personality's speed factor, lower on bends (2.4 m/s² of sideways acceleration, also for bends inside a lane: `NetIndex::bends`, looked at up to 160 m ahead, so a car brakes before the bend) and before lower limits ahead. |
| Lane changes | `lanechange.rs` | MOBIL: the change goes ahead if the car gains more than its threshold plus politeness × the loss of the cars behind, and the new follower need not brake harder than a safe limit. The change is biased towards the lane the route needs. A car in the wrong lane for its turn reroutes after 8 s. |
| Overtaking | `lanechange.rs` | On two-lane roads where the markings allow it, drivers who overtake (normal and aggressive) pass a car going under 85% of their speed in the opposing lane when the oncoming gap allows it and the pass ends at least 25 m before the lane ends. In streets under 600 m with a limit below 60 km/h nobody passes a car that moves: there is seldom a way back in. Any driver goes round a stopped wreck this way. |
| Lateral | `mod.rs` | Each car has a lateral offset in its lane and a sideways speed that eases in and out (at most 1.4 m/s² and 0.3 m/s + 22 % of its speed, 1.2 to 1.5 m/s at the top), so a lane change takes 3 to 5 s, a crawling car hardly gets sideways, and the nose points where the car goes. Cars far from the camera are worked out every half second but drawn rolling on between (`drawn_pose`). It pulls to the kerb for emergency vehicles (its tyres stay on the road; past such cars on a narrow road the emergency vehicle uses up to 0.8 m of a free opposing lane) and swerves round obstacles. It will not move sideways into a car alongside. |
| Courtesy | `junction.rs` | A car that has stood at a line for 25 s is let in by slow traffic: for the last place in an exit lane whoever has waited longest goes first, and a crawling main-road queue leaves the junction open half of the time. |
| Lights | `world.rs` | Indicators before turns and lane changes (a personality's `indicator_use`), brake lights when slowing, and hazards when crashed, broken down or on scene as an emergency vehicle. Headlights (low beam, with tail lights) when the sun is less than 4 degrees up, in rain (`rain` > 0.35) or fog (`fog_density` > 0.003). The procedural cars have lamp lenses that glow with these; materialized cars within 150 m of the camera also cast real light (two headlight spots, tail, brake and indicator lights, through `lights.rs`'s clustered lights), further ones and far cars only glow. |

### Personalities

| | speed × limit | headway s | gap m | accel m/s² | brake m/s² | politeness | red compliance | overtakes |
|---|---|---|---|---|---|---|---|---|
| calm | 0.95 | 1.8 | 2.5 | 1.2 | 1.8 | 0.6 | 1.0 | no |
| normal | 1.02 | 1.4 | 2.0 | 1.6 | 2.2 | 0.3 | 0.998 | yes |
| aggressive | 1.2 | 0.9 | 1.3 | 2.4 | 3.0 | 0.05 | 0.93 | yes |
| elderly | 0.85 | 2.0 | 3.0 | 1.0 | 1.6 | 0.5 | 1.0 | no |
| learner | 0.85 | 2.2 | 3.0 | 1.0 | 1.5 | 0.4 | 1.0 | no |

Each driver varies a little around these values. The default mix is calm 0.2, normal 0.5, aggressive 0.15,
elderly 0.1 and learner 0.05. Set it with `personalities` on `traffic_start` or `set_traffic`. Critical gap
(the smallest gap a driver accepts in priority traffic) and how hard a driver will brake for yellow also come from
the personality. The critical gap shrinks as the driver waits longer.

## Junctions

A car may enter a connector only once it holds a grant for it (`junction.rs`). Only the first car before the stop
line can ask for one. The grant needs every one of these to hold:

- **Signal**: green; permissive (a turn across oncoming traffic, gap acceptance against it); yellow only when the
  car could not stop comfortably (`yellow_decel`); never red. Approaching cars place `detector_call`s so actuated
  signals serve them.
- **Stop sign**: a full stop at the line first. **All-way stop**: then in order of arrival, ties broken by id.
- **Give way and roundabouts**: an accepted gap in the cars approaching every conflicting connector that has
  priority.
- **Close junctions**: where the lane after a junction is too short to stand in (old towns have junctions 2 to 10 m
  apart), the way through the next ones, up to four, must be free as well, and it is kept free until the car is
  through. A car that does stand there goes first, because its tail blocks the junction behind it.
- **Another way round**: after 25 s before a full road a driver looks for another exit with room and drives on from there.
- **Box clear**: room for the whole car on the lane after the junction, so a queue never spills into the box.
- **Conflict points**: every crossing or merging point of the connector (from the network's conflict list) must be
  free. A point is booked by the car inside the junction until its rear is 2 m past it.
- **Turning off**: who turns off from the same lane counts as the car ahead for as long as its tail is still in the
  way. `room.rs` measures that with the outlines of two ordinary cars, once per connector when first asked for.
- **People**: no one on a crossing the connector goes over, and no pedestrian in its way.
- **Emergency**: no emergency vehicle about to use a conflicting connector.

A car that holds a grant but has fallen behind in a queue (more than its commit distance + 5 m from the line) gives
the grant back, so a stopped queue cannot hold a junction.

A driver runs red lights only by personality (`red_compliance`, decided per trip). Every red-light run is recorded
as a violation. Entering past a stop sign without stopping is counted in `stop_sign_runs` but is not a violation event.

## People and obstacles

Each step the caller gives the simulation a list of `Obstacle { id, kind: Pedestrian | Vehicle, pos, vel,
half_len, half_width }`. In the engine this list holds NPC agents, the walking player, and vehicles that traffic
does not drive (the player's car, parked mod cars). The player counts only on foot: walking (not flying, not in
a vehicle), feet within a metre of the ground, and having moved with the movement keys (or `set_input`) since the
camera was last put somewhere by a tool. A camera placed by `screenshot`, `set_camera` or a teleport is nobody,
even standing in a lane. A car stops for a pedestrian ahead in its lane or about to step
into it. It swerves round an obstacle that is partly in its lane when the next lane is clear, and otherwise brakes,
up to emergency braking. Pedestrians walking on a crossing, or a pelican crossing that is red for traffic, close the
crossing to the connectors and lanes over it. Who waits at the kerb, or walks past on the pavement,
does not count: people wait for a gap there, and cars that waited for them would wait for good.

## Emergency vehicles

`dispatch_emergency` sends a white van with flashing hazards along the network's emergency route (it ignores closures
that are not physical). Cars ahead of it within about 110 m on its lanes pull over to the kerb and stop until it has
passed. Cars waiting at a junction do not take a grant that conflicts with it. It goes through red lights slowly once
the conflicting traffic has stopped. When it reaches its destination it stays on scene for a minute with its hazards
on, and the traffic goes round it.

## Crashes and breakdowns

`TrafficSim::crash(id, seconds, other)` (the `traffic_incident` tool) stops a car where it is, with hazards on.
In the engine, a collision the fleet reports (`fleet.recent`) that involves traffic cars crashes them too, and is
recorded as a collision violation. The cars behind queue, change lane or overtake round the wreck. When the time is up
the car drives on. A car that has not moved for `stuck_s` (300 s, SUMO's teleport time) is counted as deadlocked. In
the engine a car without a body (nobody is near it) that has waited half that long is taken off the road.

A materialized car whose body cannot follow its driver is recovered at once rather than left in the lane to be run
into: when the driver wants to go (accelerating) but the body has stood still for 6 s,
when it is more than 4 m off its path, tipped over, or more than 1.5 m above or 0.6 m below the ground. Its body is
taken away, the car drives on abstractly from its place on the lane and gets a fresh body there.
`traffic_state.bodies_recovered` counts them.
A body does not decide for itself when to stop for other traffic: the driver knows the lanes and whose turn it is. It
only keeps 0.8 m from a traffic car right ahead that goes the same way, as a last resort.

Traffic cars are `interact_only` for the vehicle levels ([VEHICLES.md](VEHICLES.md#simulation-levels)): they stay
at the Light level near the camera, where the traffic rules keep them apart, and become Rigid only next to a
physical car that is not traffic (the player's car, a parked mod car) or after a collision. Before, the policy
promoted the nearest twelve to Rigid and made any two close-following traffic cars physical ("near collision");
the rigid autopilot then overshot stops and cut corners into the next lane, which is where the crashes near the
camera came from (21 of 554 cars in a short run with 600 cars). Light cars cannot collide, so crashes between
traffic cars now happen only if someone (the player) is involved.

## Buses

![Commuters at a bus stop walk to the door of the town's bus](images/vehicles/bus_stop.jpg)

Where a town has bus stops (the planner puts them up in towns from the 20th century on), small buses go round them from
5:00 to 23:30 (`src/traffic/bus.rs`). A round takes each stop in turn, always the one soonest reached of those not yet
served; there is a bus for about every seven minutes of it, ten at most. A bus moves into the lane beside the pavement,
waiting for a gap if it must (after half a minute without one it drives past), draws in to the kerb, stands there for
16 seconds, up to 20 more while people are still walking to its door, and pulls out when nobody is coming from behind; cars overtake it where the other lane is free. The commuters who wait at
the stop ([POPULATION.md](POPULATION.md)) walk to its door and are gone with it; who is
still on the way but close runs for it. `population_info` counts
them as they reach the door (`bus_riders`). `traffic_state` lists `bus_stops` and
`buses` (the stop each goes to, `at_stop` while it stands there, and how long it has stood, `stood_s`; the engine runs on
between two calls, so use this and not the time between them). `traffic_start {buses: false}` or `set_traffic {buses: false}` leaves them out.

## Parking

Trips that end in parking reserve a space (`occupy`) when the trip starts. Spaces along the kerb are 7 m long. The ways
in and out are made for a car's own length and lock (`bays.rs`):

- **In**: from the lane beside the space. When the space behind is free the car rolls in nose first without a stop. When it is taken
  the car stops 8 to 9 m past the space and backs in, if nobody has closed up behind it. Bays in car parks are entered nose first.
- **Out**: up to 1.2 m back, then into the lane on full lock; out of a car park bay backwards. The driver waits until
  there is nobody beside the space and whoever comes can brake for the car with ease (`may_pull_out`).
- **On the way** the car stops for anybody it would touch within the next metre, on foot or not, and counts for the
  others as a car standing in the lane as far as it reaches into it. One that comes out from the kerb has the lane from
  the moment it starts.
- One that has to wait half way in for 12 s, or half way out for 4 s, goes back the way it came and tries again.
- A car that finds its way into the space blocked, or gets no gap into the lane beside it for 8 s, drives on.

Cars stay parked for 2 to 17 minutes, lamps off, and start a new trip. Parked cars at the start are placed in their
spaces. Traffic marks the spaces it uses with ids that have bit 40 set, so they never clash with other users.

## Do cars touch?

`TrafficSim::touching` (`touch.rs`) compares the outlines of all cars, people and other vehicles, and knows nothing of
the rules above. `traffic_state {touching: true}` lists what it finds now. The test `touch_survey_of_a_saved_city` runs
it over a saved road network (`AUTBOT_ROADS=<file>`, the scene's `roads`), and `cars_do_not_touch` over a small grid.
Two cars that both wait for each other are the other side of it: `morning_survey` counts cars that stand for good in 21
towns, and what the drivers say they wait for.

## Simulation levels

| Distance from the camera | What it is | Cost |
|---|---|---|
| within `materialize_radius` (220 m, at most `max_materialized` = 40) | a fleet vehicle at the Light level, given its exact lane path, standing on the drawn road. It goes Rigid only next to the player's car or another non-traffic vehicle, and becomes a soft body that dents only in a crash (at most `crash_budget`, 8, at once). Its pose is read back into the AI every frame. | the fleet's Light or Rigid cost |
| within `coarse_radius` (300 m) | abstract, updated every frame | about 0.4 µs per car |
| further | abstract, updated every 0.5 s with the same rules | about 0.6 µs per update |

Cars without a body (abstract and parked ones) within `far_draw_radius` (1500 m, 0 turns it off) are drawn as
instanced cars: the meshes every car of a kind shares (`procedural::models`, four levels of detail: up to 13 m, 34 m,
85 m and beyond), one instance per car at the simulation's own position and heading, on the ground (road decks
included, from a 2 m height cache filled as cars reach new cells), in its paint, with headlights at night and brake
lights and indicators. No physics. So a view from above a busy town looks busy. Cost: in a modern town of 8000 at
17:00 with about 900 cars, 400 to 860 far cars were drawn (one instanced draw per kind), and `traffic_state` reported
the CPU side (`ms.far_cars`) at 0.4 to 1 ms a frame on a slow container CPU, up to 2.4 ms in the first frames
after the camera jumps (ground look-ups for cells not yet cached); the GPU draws them as a few instanced draws; `far_draw_radius: 0` turns it off.

Materialized cars carry the name `traffic:<id>`. Scenes do not save them. A scene saves the traffic settings
instead (the `traffic` key), and loading it starts the traffic again once the road network is built.

## Violations

Red lights, speeding (more than 10% plus about 1 m/s over the limit for 3 s), driving the wrong way and collisions are
recorded for traffic cars and for the player's own car. The player's driving is watched against the lane it is on.
Each one emits a `traffic_violation` event (`{t, car, kind, road, junction, speed_ms, limit_ms, position, detail}`; `car` is null for the
player) that
scripts and agents can subscribe to. `traffic_state` lists the recent ones.

## Rust API

```rust
use crate::traffic::{TrafficSim, TrafficConfig, Obstacle, ObstacleKind};

let mut sim = TrafficSim::new(TrafficConfig { density: 2.0, max_cars: 100, ..Default::default() });
crate::traffic::spawn::fill(&mut sim, &mut net);           // spawn to the target density
sim.obstacles = people_and_other_vehicles;                  // each step, from the caller
sim.step(&mut net, 0.1);
crate::traffic::spawn::maintain(&mut sim, &mut net);       // respawn and recycle
let id = crate::traffic::spawn::dispatch_emergency(&mut sim, &mut net, from, to)?;
sim.crash(car_id, 120.0, None);
let json = sim.describe_car(&net, car_id);
for (kind, data) in sim.events.drain(..) { /* "traffic_violation" */ }
```

In the engine, `traffic::world::start(e, cfg)`, `stop(e)`, `running(e)` and `with_manager(e, |m| ...)` reach the
traffic of the body the engine is on. `world::step` runs every frame after the road network.

## Tests

    cargo test traffic::

These need no mod or GPU. Numbers from one run (they vary a little between runs because road network ids do):

| Test | Result |
|---|---|
| IDM queue behind a stopping leader | smallest bumper gap 1.30 m, no hard clamps |
| 4-way signal junction, 60 cars, 10 min | 370 entries (37/min), max stuck 5 s, 0 red runs, 0 conflict breaches |
| all-way stop, 60 cars, 10 min | 341 entries, max stuck 11 s, 0 stop-sign runs, 0 breaches |
| red light queue | 6 of 6 wait, then go, 0 red runs |
| MOBIL overtake on a two-lane one-way | the fast car passes the slow one |
| overtake in the opposing lane | 1 overtake, then back in lane |
| pedestrian on a crossing and in the road | stops 1.5 m before the crossing, drives on after |
| emergency through congestion | 900 m in 113 s (a normal car takes 220 s), up to 30 cars pulled over at once |
| parking | parked 0.00 m from the bay centre |
| 48 small towns, medieval to modern, full density, 17:00, 15 min | 20 of 6,544 cars wait longer than 5 min (5,678 cars in 29 jammed towns before the rules for close junctions below) |
| Medieval town in the running engine, 169 cars, full density, 8 min, camera in the centre | 7 to 9 km/h throughout on 10 km/h streets, 90 trips, no car stuck for good (before: 507 cars, 0.5 km/h, 35 stuck) |
| crash blocks a lane | 5 of 5 get round the wreck |
| architect town, 281 cars, density 3, 17:00, 10 min | 263 trips, 5315 junction entries, 0 deadlocks, 0 overlaps, 0 breaches, mean step 0.14 ms (p99 0.7 ms) |

`TRAFFIC_DEBUG=1 cargo test town_ten_minutes -- --nocapture` prints detailed overlap and stuck-car traces.

## Limits and what comes next

- Roundabouts are driven as give-way entries with circulating priority. There is no special lane discipline on
  multi-lane roundabouts. Whoever has found no gap for 100 s goes next: the others hold back.
- Merges that the road network's conflict list does not cover are handled only by the leader search (the merging
  car follows the car in the target connector), not by booking.
- Heavy congestion makes long waits from spillback: a car keeping the box clear behind a slowly moving queue can wait
  minutes (the town test peaks at about 160 s). It is congestion, not deadlock: those queues move.
- Materialized cars steer with the fleet's path follower. At the Rigid and Full levels speed is commanded, not
  modelled through the drivetrain exactly.
- Crash detection in the engine relies on the fleet's collision list. Abstract and Light cars cannot collide with
  each other, because the rules keep them apart; only cars made physical next to the player's car can crash.
- Far cars sit level on the ground at their cell's height: they do not pitch with the slope.
- The engine glue (materialize, read back, obstacles, player watching) is not covered by the unit tests, which run
  without a GPU.
- Road network ids depend on hash order, so two runs of the same scene can differ slightly.
