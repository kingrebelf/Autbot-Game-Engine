# Railways: trains between towns

`plan_railways {build: true}` joins the planned towns by a railway and runs trains on it. A double track leaves each
town's own station, climbs no steeper and bends no tighter than trains of its time can take, and goes over roads and
rivers on bridges. The trains keep a timetable: they draw out, run, brake, stop at the platforms, wait and go on.

The code is in `src/architect/railways/`. The line itself is laid by the planner of the highways
([HIGHWAYS.md](HIGHWAYS.md)), each station is a site like a port or an airport ([SITES.md](SITES.md)).

![An electric train of 2010 at the platform](images/railways/electric.jpg)
![A steam train of 1895 in a snowy wood](images/railways/steam.jpg)

## One call

    plan_settlement {name: "ashford", ...}; plan_settlement {name: "millbrook", ...}
    plan_highways {build: true}
    plan_railways {build: true}                                    # every town of the age of steam or later
    plan_railways {places: ["ashford", "millbrook"], year: 1905, build: true}
    get_railways {}                                                # stations, and where every train is now
    clear_settlement {name: "railways"}                            # line, stations and trains go again

| Technology | Trains | Line |
| --- | --- | --- |
| 5 to 6.2 (steam) | a tank engine with four wooden carriages; going back it pushes, driven from the last carriage | 70 to 95 km/h, bends of 300 m and more |
| 6.2 to 7.9 | four steel railcars with a cab at each end | up to 120 km/h, bends of 420 m and more |
| 7.9 and later | five coupled electric units with wide doors | 160 km/h, bends of 850 m and more |

Before technology 5 there are no railways, and towns of older eras get no station.

## What it does

- **Order.** The line calls at the towns in the order that makes it shortest and ends at the first and last.
- **Stations** lie at the edge of the town (of a city, as near its highest quarter as its streets allow), on level ground, away from water and roads: two platforms 140 m long with
  ramps, edge lines, lamps, seats, name boards, a roof on iron columns and a shelter; a footbridge; the station building
  with its forecourt; and a road to the town. At both ends of the line are buffers and a crossover.
- **A town that cannot be reached** is left out and `notes` says why.
- **Roads** are never crossed on the level: the line goes over them, or under a road bridge that leaves room.
- **Maps and the minimap** show the line as a dark band with pale dashes, and the stations by name.
- **Highways planned later** take the railway up and lay it again over the new roads, and so do new towns near it.

![Rails and sleepers on broken stone between the platforms](images/railways/track.jpg)
![Under the platform roof, the train at rest](images/railways/platform.jpg)

## The timetable

A train's place follows from the engine's clock alone, so nothing drifts and no two trains meet on one track. Only
trains within about 2.6 km of the player have bodies: entities tagged `railway_train`, one for each carriage, that are
never saved. `trains` sets their number, `speed_kmh` the line's top speed, `left_hand` the track they keep to.

`get_railways` gives for each train its position, its speed, the station it stands at or runs to, and the seconds until
it leaves or arrives. Events: `train_arrived {railway, train, station, leaves_in_s}` and
`train_departed {railway, train, station}`, for trains that have bodies.

## Riding

Walk up to a train that stands at a platform: the prompt says where it goes and when it leaves, and the interact button
(E, or west on a pad) takes the player aboard. Modern units open their doors on the side of the platform. Inside, the
movement keys walk along the aisle and from carriage to carriage. The button sits the player down on the nearest seat by
the window they look to, and up again; at a stop it leads out onto the platform. The view is the first person's while
aboard. The line at the foot of the screen names the next stop and counts down to it.

For agents: `ride_train {action: "board" | "sit" | "stand" | "leave"}`. `board` takes the nearest train, or the one named
by `railway` and `train`, also while it runs. Events: `train_boarded {railway, train, station, bound_for}` and
`train_left {railway, train, station}`. Whoever is moved elsewhere by a tool or flies off is no longer aboard.

![Aboard a train of 1895](images/railways/inside_1895.jpg)

## The start world

The start scene joins its newer towns by a railway of its own: Meridian Central (the future city), Millbrook (the industrial
town) and Maple Grove (the suburb). `names` in `plan_railways` gave them these names.

![A train at Meridian Central](images/railways/start_world.jpg)

## Not there yet

Trains do not hurt anyone who stands on the line, and residents do not travel by train. There are no goods trains,
signals, junctions between lines or wires over the track.
