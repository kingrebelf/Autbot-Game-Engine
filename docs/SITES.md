# Ports, airports and industrial zones

The engine plans and builds whole working places: a port with its channel, quays and yards, an airport with its
runways, stands and terminal, an industrial zone with its works and loading docks. They follow the period, stand
where they would stand, are joined to the roads, and carry the data a shipping, trucking or flying game needs.

| | |
| --- | --- |
| ![A container port with a ship of a made-up line at the quay, cranes and a full yard](images/sites/container_port.jpg) | ![An airport apron with airliners at the jet bridges of a pier](images/sites/airport_apron.jpg) |
| ![The hall of an international terminal: escalators, flight board, seats, light through the glass front](images/sites/terminal_hall.jpg) | ![Security lanes with body scanners and trays on the belts](images/sites/terminal_security.jpg) |

One call is enough:

```
plan_sites {"build": true}                      # what the nearest town and its time would have
plan_site  {"kind": "airport", "build": true}
plan_site  {"kind": "port", "year": 1890, "size": "port", "build": true}
```

Everything has a sensible default and everything can be set: `year` and `technology`, `region`, `size`, `population`,
the place (`near`, `x`, `z`, `heading`, `distance_km`), the parts (`terminals`, `works`), the names, the `seed`.
Without `build` you get the plan only: the call takes well under a second, so try a few.

`plan_city` places its port, airport and industry this way, and so does a big town with an airport. `sites: false`
leaves them out.

## Where they go

| Site | Looks for | Keeps away from |
| --- | --- | --- |
| Port | shore with deep, sheltered water close in, a short way to the open sea, level land behind | towns it would sit on |
| Airport | long level ground along the usual wind (`wind_from`), clear approaches, 3 to 9 km from town | homes under the approach, hills, other sites |
| Industrial zone | the ground beside the port, else beside the noisy airport, else the edge of town, downwind | homes upwind of its smoke |

`placed.why` says in words why the place was chosen. If nothing near suits, the call fails and says what is wrong
(too steep, too shallow), so you can pass a smaller `size` or another place.

The ground is levelled, basins are dredged, and the cut and fill is told in `notes`. Freight and passengers have their
own gates. The road from a gate to the town is as wide as its traffic needs (`trucks_per_day`), and road networks use
the same gates (`site_info`, `gates`).

## What the time decides

| Time | Port | Airport | Industry |
| --- | --- | --- | --- |
| Ancient, medieval | beach landing, timber jetties, stone moles | none | potteries, forges, sawmills |
| Sail and steam | stone quays, warehouses, hand and steam cranes, coal | grass field and a clubhouse from the 1910s | textile mills, ironworks, breweries |
| Mid 20th century | finger piers, rail, tankers | paved runways, a tower, propliners | steelworks, car plants, refineries |
| Today | container cranes, bulk, ro-ro, cruise ships | jet bridges, piers, instrument landing | logistics, electronics, data centres |
| Future | automated yards | vertical take-off pads, a spaceport | data centres, recycling, electronics |

`technology` (0 to 10) wins over the year where the two differ, so a world can have jets in 1900 or sail in 2100.

## Inside the terminal

Walk in: airport terminals and piers have full interiors that follow the size and the year.

- **A 1922 clubhouse**: one ticket counter with a baggage scale, benches, a route map, a chalked board, a radio room.
- **A 1956 terminal**: airline counters, a customs bench, a waiting room with a snack bar. No security: it came in 1973.
- **A regional terminal today**: check-in desks and self-service machines, a security hall with lanes, a lounge with
  shops, gate desks showing the next flight, carousels, car hire, washrooms.
- **An international terminal**: check-in islands under a two-storey hall, escalators, security, a parade of shops, an
  airline lounge, piers with gates, passport control, baggage reclaim, and the bag hall behind it all.

Every room and gate can be walked to; a test checks it for seven periods and ten sizes. Layouts, finishes, shops and
names change with the seed.

## Names

Airlines, shipping lines, firms, shops, towns and the site itself get made-up names, colours and codes that fit the
region and the period, on signs, aircraft, ships, desks and boards. `lore` sets your own; they win everywhere and are
saved with the scene. `make_names` makes more. See [ARCHITECT.md](ARCHITECT.md).

## Flying

`flight_procedure {procedure, runway, aircraft, stand}` returns a path as points with speeds and phases:

- `approach`: a three-degree slope to the touchdown point, the flare and the braking
- `departure`, `circuit` (upwind, crosswind, downwind, base, final), `hold`
- `taxi_in` and `taxi_out` between the runway and a stand, with the pushback

Without `runway` the end that faces the wind is used. Twelve kinds of `aircraft` have their own speeds, climb, circuit
height and runway need. `site_info {site, section: "runways"}` gives thresholds, headings, lights and landing aids.

## Sailing

`shipping_route {site, berth, direction}` gives the way from the sea up the buoyed channel, round the turning basin and
alongside, with speeds, depth and the anchorage. Each berth tells the longest and deepest ship it takes.

## Loading and jobs

`site_info {site, section: "loading"}` lists the loading places: truck docks, quays, rail sidings, aircraft stands. Each
has a position, the way to face, a zone to stop in, the goods that come and go, and a rate in tonnes per hour.

- `site_jobs {vehicle: "lorry" | "ship" | "aircraft"}` offers transport jobs between places where one makes what the
  other needs, with pay, distance and loading time. New ones come every hour of the world's clock.
- `site_cargo {site, place, pos, load | unload}` moves the goods if the vehicle stands in the zone, and says how many
  seconds it takes. Stocks are saved with the scene. Event `site_cargo`.

## Traffic

Aircraft and ships come and go by themselves near the player: they fly the approach, land into the wind, taxi to a free
stand, turn round and leave; ships use the channel and lie at their berths.

`site_traffic {on, rate, wind_from}` sets it; `site_traffic {now: "arrival"}` starts one at once. Events
`aircraft_landed`, `aircraft_departed`, `ship_arrived`, `ship_departed`.

## Looking after them

- `site_info {}` lists all sites; `site_info {site, section}` gives one part of the data in full (`runways`, `taxiways`,
  `stands`, `berths`, `channel`, `loading`, `firms`, `gates`, `keep_clear`, `operators`).
- `clear_site {site}` takes one away, with its level ground and its road. `clear_city` and `clear_settlement` take their
  sites with them.
- Sites, stocks and traffic settings are saved with scenes and save games.

## Not there yet

- Aircraft and ships of the traffic follow their paths; they are not simulated in flight or in the water.
- No lorries of the traffic back into the docks yet; a player or a script can.
- Port halls and factories are shells; only the airport buildings have interiors.
- Rail sidings have no trains.
