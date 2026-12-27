# Architect: towns, buildings and roads by rule

The architect plans what people build: where a place sits, how its roads run over the land, which buildings it
needs, where the rich and the poor live, and what is inside each building down to door widths, stair railings,
washroom counts and the space round a chair. Everything comes from rule sets that change with **era**, **region**,
**wealth** and **settlement kind**, so a medieval market town, a Roman colony, a poor modern informal settlement and a
rich American suburb come out laid out, sized and serviced the way such places really are.

Every plan is checked by an independent validator before it reaches the world. Anything that breaks a rule is
dropped and the plan says so in its `notes`.

## Quick start

    architect_options {}                                   # every knob and every choice
    plan_settlement {describe: "a poor riverside fishing village in medieval Japan", build: true}
    plan_settlement {era: "modern", region: "north_america", wealth: "affluent", settlement: "suburb",
                     population: 6000, seed: 3, name: "oakridge", build: true}
    plan_building {building: "townhouse_georgian", era: "early_modern", build: true, x: 40, z: -20}
    plan_road {to: [2400, -900], alignment: "mountain", build: true}
    validate_plan {name: "oakridge", interiors: 20}
    clear_settlement {name: "oakridge"}

`screenshot` or `multi_view` afterwards to look at it.

## The knobs

| Knob | Choices | What it changes |
|---|---|---|
| `era` | prehistoric, ancient, medieval, early_modern, industrial, modern, near_future, far_future | Road patterns and surfaces, walls, water and sanitation, which buildings exist, building codes (door widths, stair steepness, light sources), materials |
| `region` | western_europe, mediterranean, middle_east, east_asia, south_asia, sub_saharan_africa, north_america, latin_america | Street patterns, courtyard or street-facing houses, religious and civic buildings (church, mosque, temple), materials and colours, building substitutions |
| `wealth` | poor, working, middle, affluent, elite | The mix of household tiers, plot and house sizes, how strictly codes are followed (`code_compliance`), services (standpipes and dirt streets when poor) |
| `settlement` | farmstead, hamlet, village, town, city, metropolis, suburb, informal_settlement, fortress, monastic | Population and density, road pattern, which civic buildings and landmarks are due |
| `population` | number | Size, number of wells, schools, stations; landmarks appear above their population threshold |
| `seed` | number | Another take on the same kind of place. Same seed and knobs give the same place. |
| `describe` | words | Recognises the knobs above (country names map to regions), plus *river*, *coast*, *hill*, *walled*, *grid*, *organic*, *linear*, *radial*, *car-free* and a population number. Knobs you also pass win, also a `year` over a period the words sound like ("industrial city"). |
| `rules` | object | Deep-merged over the resolved rule set. Any field `describe_rules` shows can be changed. |

Examples of `rules` overrides:

    {"roads": {"pattern": "grid", "grid_spacing_m": [90, 110]}}       # a planned grid town
    {"population": {"density_per_ha": 120}}                           # denser
    {"fortification": {"kind": "wall", "min_population": 0}}          # walled even if small
    {"site": {"water_weight": 3}}                                     # hug the river
    {"interior": {"doors": {"interior": {"width_m": 0.9}}}}           # wider doors
    {"landmarks": [{"building": "stadium", "min_population": 0, "chance": 1, "max": 1, "placement": "edge"}]}

Arrays replace, objects merge. Keys starting with `_` are ignored.

### Time period and technology

`year` (negative = BCE) and `technology` (0 to 10) say when a place is built and what its builders can do. The year picks
the era, which decides how things look and how people live. Technology decides what can exist at all:

| From | Level | Usual from |
| --- | --- | --- |
| sails, stone quays, paved roads | 1.2 to 2 | antiquity |
| ocean-going ships | 3.6 | 1450 |
| steam, railways, steamships | 4.7 to 5.1 | 1780 to 1850 |
| airfields, motor roads | 6 | 1910 |
| paved runways, motorways, instrument landing | 6.5 to 6.8 | 1935 to 1950 |
| jets, containers, jet bridges | 7.1 to 7.3 | 1958 to 1970 |
| driverless freight, vertiports | 9 | 2045 |

Technology follows the year unless it is given, so `{year: 1850, technology: 6.5}` is a steam age with airfields. A call
that names no period uses the world's own: the settings `world_year` and `technology`, or `technology {year: 1890, set:
true}`. `technology {year}` lists what can be built. The numbers are in `rules/architect/technology.json`.

### Names and signs

`make_names {kind, count, year, region, town}` makes up names: `airline` in 1955 gives "Trans-Riviera Airways", `bakery`
in Pompeii "Pistrina Felicis". The same seed gives the same name, and signs in the world use the same function
(`architect::names::company`). To give a world names of its own, fill the lore book:

    lore {kinds: {airline: [{name: "Skylark Air", code: "SK", colors: ["#12315c", "#ffffff", "#d8412f"]}]},
          sites: {"harbour/12": "The Gilded Eel"}, words: {family: ["Holt", "Varga"], place: ["Dunmere"]}}

Every shop, inn, pub, bank, office and factory of a town has a name, on a sign hung where its building has a board
(`src/architect/signs.rs`): painted on the plaster in Roman capitals, a picture of the trade on an iron bracket in the
Middle Ages, gilt letters on a painted fascia, cut-out letters that glow after dark. `get_plan {name}` gives each
building's `name`. Site ids are `<plan>/<building id>`; when `lore` changes a name, the signs of towns that are already
built are hung anew. The sign is an entity of its own (`data.sign`, `data.trade`, `data.site`).

![A town gate and a barber's sign in a medieval village](images/towns/gate_and_sign.jpg)

`kinds` names companies of a kind, `sites` one building, `words` the words other names are built from. The book is saved
with the scene. `architect::lettering::write` puts a text on any plane as a mesh; `face_for` picks its typeface by year.

## How rules are layered

`base` → `era` → `region` (and the region's `by_era` block) → `wealth` (and its `by_era`) → `settlement` (and its
`by_era`) → your `rules`. Each layer is plain JSON in `rules/architect/`. A `substitute` map swaps one building type
for another (a mosque for a church in the Middle East). A wealth tier with no housing of its own borrows from the
nearest tier, so every combination of knobs resolves; the tests check all of them.

To change the rules for good, edit the JSON files. A `rules/architect` folder in the engine's working directory or
next to the executable overrides the built-in copies, so a game can ship its own rules without rebuilding.

## Settlements

The generator works in this order, reading every number from the rules:

1. **Size** from population and density. Big cities are planned as their core plus main services (raise `max_buildings`).
2. **Site** (with `find_site`): water nearby, flat ground, high ground for defence, weighted by era, and as little earth
   to move as can be found. Then the land is **graded** (see [Grading the land](#grading-the-land)).
3. **Centre**: market place, forum, plaza, green or none.
4. **Streets** by pattern: organic, grid, radial, linear, cul-de-sac, cluster (see [Streets](#streets) below). Exits
   are routed over the land to the edge of the area.
5. **Walls**, gates and towers where the era and size call for them, with a clear zone outside.
6. **Civic buildings and landmarks** placed where their rule says: centre, main street, waterfront, high ground,
   edge, outside. A lighthouse, marina or watermill is left out where there is no water. Each has a population threshold, a chance and a maximum, so a town of 8,000 gets a gas station,
   school, police and fire station, and a city gets a stadium, opera house, hospital, metro stations and an airport
   (a whole one, planned as a site of its own: [SITES.md](SITES.md)).
7. **Plots** shoulder to shoulder along the streets: medieval burgage strips, Roman insulae, suburban lots. Corner
   plots go to the more important street. If the streets hold too few plots or far too many, the whole place is laid
   out again a little larger or smaller, so a town is as big as its people need.
8. **Homes by wealth tier**, richest first. Each tier takes the plots it prefers (by the water, high ground, near the
   centre, quiet streets); rich tiers merge plots, poor tiers build informally where the rules allow.
9. **Water points** within walking distance, street lights, bus stops, hydrants, cemetery, fields sized by people.
10. **Validation and repair.** Streets nobody lives on are taken back, unless others are reached by them.
11. **Seating**: every plot is levelled at the height of its street (up to 3.4 m of cut or 2 m of fill), so front doors
    are a step or two up from the pavement on a hillside too.

![A main junction of a modern town](images/towns/junction.jpg)

## Roads

Roads are routed by A* over the terrain with a cost for length, grade, earthwork, water, turning and a wander noise.
The **alignment** decides the character:

| Alignment | Character |
|---|---|
| `roman` | Straight lines between sighting points; cuts and fills rather than detours |
| `contour` | Follows the lie of the land, gentle grades, many bends |
| `track`, `footpath` | Wanders, steep, fords streams |
| `town_street` | Short, follows the plots |
| `mountain` | Switchbacks with hairpins where the slope is too steep |
| `highway` | Wide curves, cuts, embankments, bridges and tunnels |
| `section_line` | Straight along the compass, the American grid |
| `boulevard` | Straight and wide |
| `suburban` | Curving, cul-de-sacs |

The path is simplified and its corners are rounded at the design radius R = V² / (127 (e + f)) for the class's design
speed. Bends tighter than that carry an advisory speed, as on real roads. The vertical profile keeps within the
class's maximum grade, bridges water with clearance and records cuts, fills, bridges, tunnels and fords.

The rules name the class of each kind of road: `roads.arterial_class` for the main roads (in a grid town, the two
through the centre), `street_class`, `lane_class`, `path_class`, and `exit_class` for the country roads that leave a
grid town from its edge (empty: the arterial class). A modern North American town has four-lane asphalt main roads
with sidewalks and paved section-line county roads out of town; from the modern era on, the main roads of towns,
cities and suburbs are paved (a test holds every combination to it).

### Streets

Towns grow the way real ones did (`src/architect/streets.rs`). The old roads that pass through come first; every other
street leaves an existing one at a right angle and is traced step by step until it meets another street, water, ground
too steep for it or the edge of town. What it follows while it is traced is the character of the place:

| Pattern | How its streets run |
|---|---|
| `grid` | a survey: blocks of one size, long side to the slope, main streets carrying the numbers out of town |
| `organic` | the way of the main road and the contours, with staggered junctions and back lanes |
| `radial` | out from the centre, joined by rings |
| `linear` | one street through, short lanes behind it, a green beside the road |
| `cul_de_sac` | collectors off the main road, closes off the collectors, some of them loops; houses turn their back on the main road and only the shops near the middle front it |

A street that ends in the open gets a turning circle when cars use it. At a junction the streets meet at one height and the kerbs drop across the crossing.

Main roads run on into the country at both ends, over the hill or round it, so a town is never an island of streets.
The roads from one town to the next start where these end: see [HIGHWAYS.md](HIGHWAYS.md).

### Grading the land

A place planned on hills shapes its land first, as its builders did (`src/architect/grade.rs`). The ground is smoothed
only as far as its streets need: to 8% for a survey grid, 11% for radial towns and suburbs, 13% for towns that grew along
their lanes. It moves at most about 28 m of earth for grids and suburbs and 16 m for older places, eases into the hills
round it, and leaves rivers and shores alone. When the streets are laid, the ground is moved once more to follow them, so
a street that had to be cut in or banked up to keep its gradient takes the land beside it along, and houses stand level
with their street. The plan's notes say how much was cut and filled. A city is graded in one piece. The result is a
lattice of sloping discs among the [terrain edits](TERRAIN_EDITS.md), taken back with the town by `clear_settlement`.

To make a plan's roads drivable, call `road_network_build {settlement: "<name>"}`: it builds lanes, junctions with
signals and signs, crossings, sidewalks and parking from the plan's roads and car parks, with rules from its era.
See [ROADS.md](ROADS.md).

## Interiors

`plan_building` lays out rooms by plan type (single, row, corridor, hall, courtyard; flats and hotel rooms get their
own suite plan), then adds:

- **Doors** sized by kind: entrance, interior, bathroom, accessible, closet, service, public, wide, garage, fire exit.
- **Stairs** worked out from the storey height: risers at most the era's maximum, treads at least its minimum, the
  2R + T pace in the comfortable range, landings at least the stair's width, a handrail from the era's riser count at
  the right height, guards beside open drops and round stairwell openings. Modern rules follow the IRC/IBC
  (196 mm riser, 254 mm tread, 914 mm width, 2032 mm headroom, 864 to 965 mm handrails, 914 mm guards).
- **Washrooms** from IBC plumbing fixture ratios by occupancy; separate men's and women's rooms when the count is high,
  an accessible WC where the era has accessibility rules; latrines or privies in eras and places without sewers.
- **Windows** to the room's glazing ratio, clear of doors.
- **Lights** from the room's lux target: lumens = lux × area / efficiency, with the era's light source (LED, gas,
  oil, candles, torches).
- **Trades**: each shop has one (`rules/architect/trades.json`: 39 of them, from the scribe and the money changer to the
  laundrette and the print lab, each with its period, regions and wealth) and is fitted out for it: ovens and loaf racks,
  a meat case and rails, bolts of cloth, a barber's chairs. A town mixes them, so that neighbours differ;
  `plan_building {building: "shop_house", trade: "bakery"}` picks one. Homes, pubs, lobbies and offices vary their
  furniture the same way: an entry of a room in `rooms.json` can have a chance, a choice of pieces and a period.
- **Furniture** with clearances (NKBA kitchen aisles, room round beds and tables, space behind seated diners), door
  swings kept clear, then proven walkable on a 10 cm grid: a path of main-path width between every pair of doors,
  and every item reachable at access width.

## Public buildings

Sixteen kinds of public building are planned by department instead (`src/architect/civic.rs`, `rules/architect/civic.json`).
Each room belongs to a department, each department to a zone (`public`, `staff` or `secure`), and the zones are kept apart:
the public side lies round the entrance hall, staff rooms behind it, and what must be locked at one end or upstairs.

![Rooms of public buildings](images/civic/rooms.jpg)

| Building | Departments |
|---|---|
| `police_station` | front desk, custody (cells, interview rooms, evidence), patrol (briefing, armoury, lockers, kennels), investigation, communications, command, welfare |
| `fire_station` | engine house with bays, turnout gear and pole; watch room, quarters, crew rooms, gym |
| `hospital` | emergency with its ambulance hall, imaging, surgery with scrub and recovery rooms, intensive care, maternity, wards, diagnostics, outpatients, support (pharmacy, laundry, kitchen, mortuary) |
| `clinic`, `school`, `library` | consulting and staff; classes, sciences, arts, sport, common rooms, administration; lending, reference, staff |
| `courthouse` | courtrooms with public, judge's and custody doors of their own, jury rooms, chambers, cells, registry |
| `town_hall`, `post_office`, `museum` | council chamber, public services, offices; counters, sorting; galleries, collections, visitors |
| `prison` | gate, cell wings on galleries, visits, regime (workshop, classroom, chapel), security, administration |
| `water_treatment`, `sewage_works`, `power_station` | pumping, filters, dosing, laboratory, control; inlet screens, blowers, sludge; turbines, boilers, switchgear, control |
| `stadium`, `arena` | the main stand: ticket hall, changing rooms, medical, boxes, press, match control |

    plan_building {building: "police_station", year: 1955, region: "north_america", seed: 7, build: true}
    plan_building {building: "hospital", floors: 4, title: "Holt Memorial Hospital", build: true}

- The answer lists `departments` with their zone and rooms. A **seed** changes the size, the choice of optional rooms, their
  order and the furniture; the same seed gives the same building.
- **Period.** `year` and `technology` decide the equipment. A police station of 1955 has typewriters, card files and a
  switchboard, one of 1890 a stable and a telegraph room, one of 2090 light tables. The `tech` table of `civic.json` says
  from which level a room or a piece exists, and until which.
- **Signs.** Plates with a room number beside the doors, a directory and the name of the house in the entrance hall, exit signs
  over the ways out, and the name over the front door, in the letters of the time.
- **Names** are made up from the town's ("Holt Free Library"). `title` names one building, `town` in `plan_settlement` and
  `plan_city` the town, and `lore {sites: {"<plan>/<building id>": "Saint Olave's Infirmary"}}` a building of a town before
  it is planned. `plan_settlement` and `plan_city` list every public building with its name and id.
- **In towns** they come with the population and the period (`civic` in `rules/architect/eras.json`; `needs` in
  `technology.json`: water works from steam, sewage works from electricity). Works get settling tanks, filter beds and digesters
  behind them, prisons a wall with watch towers and a gate, stadiums and arenas a main stand against the bowl.
- To add or change a building edit `civic.json`: departments are lists of rooms and suites with counts, chances, eras and floors;
  `sets` place the furniture of a room. `tools/archlab` plans and draws one in seconds (`civic`, `views`, `sheet`).

![A stadium, a sewage works, a Victorian prison and a water works in their towns](images/civic/grounds.jpg)

## What the validator checks

Errors (the plan is fixed or the item removed): rooms inside the shell and not overlapping; every room reachable from
an entrance through doors and stairs; doors in walls and wide enough for their kind; stairs climbing the full storey
with legal risers, treads, width, headroom, landings, handrails and guards; required furniture present; furniture
inside rooms, not overlapping, and walkable; enough WCs; buildings clear of roads, squares, walls and each other, on
ground they can stand on and above the flood line; roads within their grade, not through water without a bridge or
ford, with signed tight bends.

Warnings (real places get these wrong too): dark or dim rooms, long walks to water, homes far from a road, too few
homes for the population.

In poor and informal places (`code_compliance` below 0.75) door widths, corridor widths and room sizes are warnings,
not errors. Stairs, access and structure are always errors.

## Drawing

`build: true` draws plans with the building kit (`src/architect/kit.rs`): modelled meshes built in code from the
plan, with procedural materials in the entity shader, no texture files.

- **Buildings** are real façades: walls of brick, ashlar, rubble, plaster, siding, half-timbering, mud brick or
  concrete by era, region and wealth; windows set in reveals with frames, glazing bars, sills, lintels and shutters;
  glass with rooms behind it (interior mapping, some lit at night); panelled doors with steps down to the ground;
  floor bands, cornices, quoins and corner boards; shop fronts on the ground floor of shops; gable, hip, shed,
  sawtooth, cone, pagoda and flat roofs (parapets, rooftop plant, solar rows) in tile, slate, shingle, thatch,
  metal or green roofing, with ridge caps and chimneys. Landmarks are drawn by form: churches and cathedrals with
  towers and spires, castles and palaces with crenels, domes and minarets, curtain-wall towers and skyscrapers,
  pyramids, pagodas, stadiums, stone circles, windmills with sails.
- **Roads** follow the [graded centreline](ROADS.md#how-the-architect-grades-a-road). The architect cuts and
  fills the ground to support the pavement and blends both banks into the hillside. Surfaces by era and region (asphalt with
  lane markings and repairs, setts, flagstones, concrete, gravel, dirt with ruts), with kerbs and pavements where the
  rules give them. Streets and lanes bridge water only (the sea or a river); faster roads also bridge deep dry valleys. Stone bridges are arched, with cutwaters on the piers; later eras build concrete beam bridges. Squares and yards are paved patches draped the same way.
- **Fields** are crops that stand in rows on tilled ground (ripe and young cereal, stubble, ploughed furrows, vegetables, vineyard and
  orchard rows, paddies, pasture), with a boundary that suits the place: hedges, dry stone walls, post and rail,
  wattle, paddy bunds; medieval open-field strips have none.
- **Footpaths** (`src/architect/trails.rs`): in a walled town, paths worn into the open grass from the streets to the wall
  towers. The cheapest way over the land wins (slopes cost, plots and fields are shut), and a path that is there already is
  joined. Entities tagged `footpath`.
- **Yards** (`src/architect/yards.rs`) belong to the region, era and wealth: front walks and drives to the garage,
  lawns, vegetable beds, picket and board fences, hedges, brick, block and mud walls, trees; loading yards behind
  works, laid-out car parks; and squares as they are used: lawns and paths for parks and greens, paving, trees, benches
  and stalls for market places.
- **Walls, towers and props**: crenellated town walls, round towers with arrow slits and slate cones, lamp posts
  (lanterns in old eras; modern lamps cast light at night), wells, pumps, hydrants, bus stops, market crosses,
  fountains, stalls and benches. With the prop pack (`assets/props`) benches, lamps and pumps are textured models, and
  bins, post boxes, shop stands, barrels, pallets, building site gear and more are added by year, region, wealth and
  what the building beside them is. See [PROPS.md](PROPS.md).

### Skylines and towers

`src/architect/skyline.rs` decides how high a place builds and what its towers look like.

![Downtown of a city of 300,000: brick setbacks, a stone crown, round, stacked and glass towers](images/skyline.jpg)

- **Height.** The tallest building follows the number of people (about 12 storeys for 10,000, 20 for 50,000, 40 for
  300,000, 60 for a million, 82 for 3 million), times the region's `height_factor` (`rules/architect/regions.json`: western
  Europe 0.6, East Asia 1.25), wealth and year. A few towers come near it; the rest step down with the distance from the
  middle. In a city the people of all districts count.
- **By hand.** `plan_city {skyline: "supertall"}` (or `none`, `low`, `medium`, `high`), the same as words in `describe`
  ("a low rise city", "a city of skyscrapers"), or numbers: `rules: {skyline: {tallest_floors: 60, towers: 0.5, spread: 1}}`.
  `designs: {deco: 4, crystal: 0}` there makes a design more common or leaves it out (1 is usual).
- **Designs.** 21 of them, each with the years it was built in, the heights it suits and whether it holds flats or offices:
  international, deco, bundled_tubes, crystal, twisted, cylinder, octagon, postmodern, diagrid, stacked, wedge, blades,
  concrete_grid, sky_gardens, ribbon, sail, point_block, waves, brick_slab, pencil and chicago. A tower avoids the designs of the
  towers around it. `data.kit` of the entity holds its number (`design`) and year (`built`) among the `params`.
- **Drawing.** `src/architect/kit_towers.rs` draws the shape; the wall is one surface per side in the material `M_FACADE`,
  whose shader (`facade` in `shaders/entity.wgsl`) works out frames, panels, glass and rooms. Beyond
  `cluster_m` (2 km, see `city_lod`) the merged blocks keep each tower's shape and the same wall.

Kit buildings are unit meshes scaled to the building's box, so colliders, navigation and mass read the entity's scale
as before. Each kit entity keeps its recipe in `data.kit`; a saved scene rebuilds the meshes from it when it loads.
Interiors (`plan_building`) are drawn as floors, walls with door and window openings, stairs tread by tread,
railings, furniture and lights. A build stops at the world's limit of 262,144 entities (or `max_entities`); landmarks
are built first and anything left out is listed under `built.skipped`. The renderer draws what is big enough on screen.

Building a settlement also makes room for it, as builders do: the forest is cleared over the built-up area and over
groups of fields (terrain `clear` edits, keeping some free for you), and the trees along roads and on
outlying sites are felled and removed (the destruction change layer, so they stay gone when you leave and come back).
`built.clearings` and `built.trees_removed` say how much. `clear_settlement` takes the clearings out and puts the
trees back. Pass `clear_vegetation: false` to build into the forest as it stands.
`field_planes: true` draws fields as flat coloured planes instead of crops (a diagram look that does not follow
rolling ground).

Every household gets a home. When the streets do not give enough plots, the planner lays out back lanes and side
streets, cuts plots short behind them (as back lanes cut medieval burgage plots), lets the place spread up to half
again its radius, joins neighbouring plots for blocks of flats, and as a last resort lodges households two to a
house (only modest homes take lodgers). The plan's `notes` say which of these it did.

Each wealth tier gets its fair share of the plots: the rich choose first, but cannot take the plots the rest of the
town needs. A place too big for `max_buildings` is planned as its core, and the core is given its share of the
households. Settlements whose layout sets `alley_m` (informal settlements) also pack small plots back to back along
alleys between the streets. Fields are tilted to the ground under them.

## Cities and districts

`plan_city` plans a city as several districts, each with its own identity, joined by arterial roads:

    plan_city {build: true}                                                  # a full modern city round the player
    plan_city {describe: "a harbour city with a financial district, docks and an airport", seed: 4, build: true}
    plan_city {districts: [{kind: "downtown"}, {kind: "residential", wealth: "elite"},
                           {kind: "residential", wealth: "poor", population: 4000}, "industrial", "parks"],
               era: "industrial", region: "western_europe", name: "millbridge", build: true}
    get_plan {name: "millbridge"}                 # the city: districts, totals, plan names
    get_plan {name: "millbridge/downtown"}        # one district in full
    clear_city {name: "millbridge"}

| Kind | Identity | Ring |
|---|---|---|
| `downtown` | office towers and blocks, skyscrapers, hotels, restaurants, high-rise flats on a tight grid round a plaza | core |
| `residential` | homes by the district's wealth (`wealth` per district), a few corner shops, schools, clinics, churches | inner |
| `shopping` | shop houses, supermarkets, a mall, cinemas, restaurants, car parks | inner |
| `parks` | parks (lawns, paths, a pond, trees, benches), sports grounds, sometimes a stadium | inner |
| `construction` | fenced lots with a tower crane, a rising concrete frame in scaffolding and site cabins | inner |
| `waterfront` | marinas (pontoons and moored boats), boathouses, restaurants, hotels, flats, a lighthouse; placed on the shore | water |
| `industrial` | an industrial zone of its own: works by period with yards, gates and loading docks ([SITES.md](SITES.md)) | beside the port or airport, or at the edge |
| `rural` | farms: barns, a windmill, farmhouses and fields | edge |
| `airport` | a whole airport of the size the city needs ([SITES.md](SITES.md)) | a few kilometres out, along the wind |
| `port` | a port with quays, cranes and yards ([SITES.md](SITES.md)); in a default city when water is near | the best shore |

Each district is planned by the settlement generator with its own rules from `rules/architect/districts.json`: a
settlement kind, wealth and population, the homes it builds and the workplaces that take a share of its plots (the
plots they like best: downtown offices take the centre and the main streets, marinas the water's edge). Older eras
get their own versions (`by_era`): a medieval downtown is guildhalls, market halls and merchants' houses round a
cathedral; there are no airports before the industrial era. `rules_in` holds rules for one era alone: from 1920 on
downtown and shopping streets have a parking lane on each side and wide pavements.

Without `districts` or district words in `describe` you get a full city: downtown, affluent, middle and working
residential districts, shopping, industrial, parks, construction, rural fringe, an airport (`airport: false` leaves
it out) and a waterfront and a port when water lies within about 3.5 km. `sites: false` keeps to plain districts: an industrial estate
of warehouses and a small airfield, and no port. `population` scales the districts' default sizes;
`max_buildings` caps any one district (a bigger one is planned as its core).

Layout: the core district stands on the centre (or the driest spot near it); the others are placed ring by ring
round it, inner kinds first, each on the nearest free spot that is dry and even (the waterfront wants a shore), at
least 40 m from its neighbours; edge kinds go beyond everything already placed. The city is planned twice: the first
plans show how much ground each district really covers, the second sets them out against each other with those sizes.
Arterial roads (highways beyond 2.5 km) join each district to its nearest neighbour nearer the centre and to the
others beside it, so the main roads form loops. They run from the end of one district's main street to the next one's
and go round the houses. Anything one district would build on
another's roads or buildings, or on an arterial, is left out and noted. The same seed and knobs give the same city.
The districts leave room for the port, the airport and the industry, which come last. A district the ground has no
[terrain edits](TERRAIN_EDITS.md) left for says so in its `not_built`; the rest of the city is built.

Every building site in every stored plan (cities and plain settlements) carries `district` (its district's name,
`""` in a plain settlement) and `jobs`, its workplace capacity: floor area (footprint times floors) divided by the
floor area per job of its occupancy (offices 20 m2, shops 40, factories 60, warehouses 150...; the `jobs` table in
`rules/architect/base.json`), fixed counts for parks and construction sites, and 0 for homes. Homes carry
`households` and `occupants`. Rust code reads every stored plan's buildings with
`architect::agent::stored_buildings(name)`. Districts are sent to navigation as places of kind `district` when
the city is built, so maps and the minimap label them and NPCs can be sent there; `nav: true` sends every road and
building too.

A full city of 11 districts at half the default population plans about 1,500 buildings and 150 street features.
Built, it takes one entity per building and prop (parks, construction sites, rail yards and marinas take a few
dozen each) plus road pieces and fields. The build reports `built.entities` per district and in total and never
goes past `max_entities` (default: what is left of the world's 262,144 entities; the renderer draws what is big
enough on screen within `entity_budget`, see [PERFORMANCE.md](PERFORMANCE.md)).

**Building in a world that has towns already.** The city looks at what stands there. A town where its heart goes makes
way (the `notes` name it, `undo` brings it back); towns further out keep their ground, the districts go round them and
the main roads lead to their streets. A highway network within 12 km is taken up and laid again round the city; without
one the city gets its own lane network (`lanes: false` leaves it out). Houses that end up under a port, airport or its
road make way too. `clashes` in the result lists what is still wrong, if anything: `building_on_road`,
`parking_on_road`, `buildings_overlap`, `kerb_across_lanes`, `doubled_road`, `step_between_roads`,
`loose_end` (a street that just stops) and `width_step` (a road that goes on narrower with a jump in its kerbs), each with
its place.

## Building distance tiers

Built settlements and cities change what they show with the player's distance (`city_lod` reads and sets it):

| Distance | Tier | What is drawn |
|---|---|---|
| beyond `cluster_m` (2000 m) | cluster | each 200 m block of a plan is one merged proxy mesh, a body with its roof per building in its colours, a tower with its own shape and windows; the block's buildings and street props are hidden. Begins sooner where [world streaming](WORLD_STREAMING.md) puts buildings away before that, so a town keeps its skyline; streets are never put away |
| `facade_m`..`cluster_m` (500 to 2000 m) | exterior | the building-kit meshes as built |
| `near_m`..`facade_m` (100 to 500 m) | facade | the same meshes; at this range the kit's glass shows the rooms behind it (interior mapping: walls, floor, ceiling, furniture, curtains, varied per window, some lamps on after dark) |
| within `near_m` (100 m) of a door | near | the building's furnished interior (floors, walls with doors and windows, stairs, railings, furniture, lights) is spawned inside its shell, nearest buildings first, at most `max_interiors` (3) at once |
| within `enter_m` (6 m) of the door, or inside | inside | the shell stops colliding, and is hidden from the doorway on, so the player walks into the furnished rooms; until then the rooms are hidden and only their lamps shine out. The front steps, porch or terrace are solid pieces of their own |

    city_lod {}                                   # settings and what is loaded now
    city_lod {near_m: 60, max_interiors: 2}       # fewer interiors
    city_lod {cluster_m: 1200}                    # proxies sooner
    city_lod {enabled: false}                     # everything as built, no interiors

The rooms are cut to the footprint the plot allows: what is optional goes first, then bedrooms, then every room but the
needed ones; a shallow cottage has its rooms side by side and a narrow house one behind the other. A building whose rooms
still do not fit stays shut.

Interiors come from the same floor plans `plan_building` makes (to the era's codes) and are taken away when the
player walks off (with 20% slack so the edge does not flicker). Parks, pitches, rail yards, construction sites,
airports and buildings over 3,000 m2 of floor or six storeys get none, public buildings, airport terminals and piers excepted: those have
their rooms whatever their size (a stadium in its main stand). Above three storeys only the player's own storey and the ones above and
below it are furnished. Rooms are planned and modelled on another thread and put into the world some 160 pieces a frame,
so walking up to a hospital does not stop the game; `city_lod` shows `arriving` meanwhile. Proxies and interiors are runtime
only (tag `lod_transient`): scenes are saved without them and they are rebuilt when needed. Hidden entities are not
drawn and do not count against the renderer's `entity_budget`. The work runs four times a second from the engine's update.

## Research behind the rules

- Medieval English town plans (burgage plots, wedge-shaped market places, churches and castles at the centre):
  Herefordshire Through Time and Conzen's town-plan analysis.
- Roman colonies: cardo and decumanus grid, forum at the crossing, insulae.
- Stairs, guards and handrails: International Residential Code R311.7 and R312, IBC 1011.
- Plumbing fixtures: IBC table 2902.1.
- Kitchen and dining clearances: NKBA planning guidelines.
- Curve radii and grades: AASHTO Green Book and TxDOT Roadway Design Manual minimum radius tables.
- Informal settlements: UN-Habitat descriptions of self-built housing, standpipes and pit latrines.
