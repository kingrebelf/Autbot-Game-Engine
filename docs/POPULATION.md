# Population: residents, daily life, reactions and city events

A town or city built by the architect (`plan_settlement`, `plan_city`) can be given its people. Every resident is
a person the engine keeps for as long as the world exists: a name, an age, a home, a job and its hours, family,
friends and coworkers, a personality, things they like, money, needs, a mood, memories and an opinion of the
player. They live their days by themselves whether or not the player is near, see and hear what happens around
them, react in character, tell their friends, and are saved with scenes and save games.

![Residents on their way to work at half past eight, in the headless engine](images/residents_street.jpg)

## A city comes alive by itself

When what `plan_settlement` or `plan_city` builds stands, or a scene with it is loaded, its people move in, its
streets get lanes, traffic lights and crossings, and traffic starts. Nobody has to ask. The people are made on another
thread, the road network in one go as soon as the last building stands. Towns from before 1912 get people but no cars, also when they share a world with modern ones, and people from before 1900 wear plain wool and linen instead of today's clothes.

- The setting `city_life: false` (`set_settings {"city_life": false}`) turns it off: then only what you ask for
  happens.
- What you do by hand counts: a population from `populate_district`, a network from `road_network_build` or traffic
  from `traffic_start` is left as it is, and people sent away with `clear_population` or traffic stopped with
  `traffic_stop` do not come back by themselves.
- Another plan under the same name gets new people; those of a plan that is cleared leave.
- A scene does not hold tens of thousands of people it can make again: above 4,000 who came by themselves it keeps only
  what the player changed about them (opinions, memories of the player, injuries, arrests), and the plans and the seed do
  the rest. The road network is made again as well.

## Quick start

    plan_city {name: "metro", population: 3000, build: true}      # or plan_settlement {...}
    populate_district {plan: "metro"}                              # the people
    population_info {}                                             # what everyone is doing now
    query_residents {occupation: "nurse", activity: "work"}
    get_resident {name: "Ruth"}                                    # one person in full
    population_stimulus {kind: "gunshot", by: "player"}           # something happens
    reputation {}                                                  # what people think of the player
    city_events {}                                                 # what is going on in the city
    trigger_event {kind: "performance"}                            # a street performer, here

`poll_events` reports `crowd_reaction`, `witness_report`, `emergency_response`, `city_event_started` and
`city_event_ended`.

## Who lives here

`populate_district` reads the buildings of a stored plan (or every district of a city). Each building site knows
its `households`, `occupants`, `jobs` (workplace capacity from its use and floor area) and `district`.

- **Households** fill the homes: one or two adults, children, now and then a grandparent, with names from the
  region's naming tradition (eight sets: North America and Western Europe, the Mediterranean, the Middle East,
  South Asia, East Asia, Latin America, sub-Saharan Africa).
- **Jobs** follow the buildings: a hospital has nurses, doctors, orderlies and receptionists; an office tower
  office workers, managers and accountants; a mall shop assistants, cashiers and security; a factory, a school, a
  police or fire station, a church, an airport, a construction site, a farm... Every workplace gets its share of
  the workers there are, so the hospital is staffed even when the malls have more jobs than the town has people.
  Children go to the nearest school; over-67s are retired.
- **Work out of town**: when the town's own buildings have too few jobs, most of the others work elsewhere. They walk to
  the nearest bus stop and wait for the bus, or drive out by the widest road, are gone for the working day and the ride
  (`doing: "out of town"`), and come home the same way. When traffic runs, the bus really comes
  ([TRAFFIC.md](TRAFFIC.md#buses)): they wait up to 25 minutes for it, walk to its door and get on (`bus_riders` in
  `population_info`). `query_residents {near}` leaves out who is out of town. `populate_district` counts them as `commuters`. Some parents
  keep house (`homemaker`), and 3 to 17% of the rest are out of work, more in poor homes. In a plan from before 1920
  nobody has a car: people work the fields around the village or a trade at home.
- **People from elsewhere**: a downtown has several times more jobs than people. When a plan has at least 200 empty desks,
  part of the city's planned population that found no home in it comes in for the day by train, bus or car
  (`incomers`), most to work, one in eight to look round, shop and eat, and goes home in the evening. Metro and railway
  stations are ways in and out like bus stops, and draw from further round.
- **Hours**: office hours, school hours, shops on two shifts, bars in the evening, farmers at dawn, builders early,
  nurses, police, firefighters and guards on three shifts round the clock, some working weekends.
- **Character**: five personality traits (openness, conscientiousness, extraversion, agreeableness, neuroticism),
  likes (park, cafe, bar, shopping, worship, sport, reading), money by wealth tier and wage, a car or not, looks
  (height, skin tone, clothes colours).
- **Relationships**: partners and family in the household, coworkers, and friends, mostly from nearby homes and of
  similar age. Each tie has an affinity from -1 to 1; arguments create rivals.

The same plan and seed always give the same people. `populate_district` again for the same plan replaces them;
`clear_population` removes them.

## How they spend the day

Needs change hour by hour with what each person is doing: energy (sleep restores it), hunger (meals), social
(company) and fun (leisure). Mood follows how well needs are met, money worries and personality; fear and anger
fade within hours; memories fade over days to weeks, faster for the calm.

When an activity ends, the resident chooses the next by **utility**: each option is scored from their needs,
character, the hour, the day of the week, their shift, their money and what is open now, and the best wins.

| Option | What raises it |
| --- | --- |
| sleep | night (their own bedtime from age, character and shift); exhaustion in the day gives a nap |
| work / school | their shift today, conscientiousness |
| eat | hunger, meal times; eating out if they can afford it and like company |
| socialise | loneliness times extraversion: a friend's home, or a bar, cafe or park they like |
| leisure | boredom: the park, a sports ground, a library, by what they like |
| shopping | money, liking shopping |
| worship | the weekly day, for those who like it |
| errand | now and then, at a civic building in office hours |
| home | the fallback; fear and late evenings make it stronger |

Rain makes parks and squares less tempting. Places have opening hours by what they offer (bars 16:00 to 02:00,
shops 09:00 to 21:00, cafes 07:00 to 20:00...), and nobody picks a closed one.

Going somewhere is a trip from door to door that takes as long as walking (or driving, for car owners going more
than 1.2 km) really takes. People set off for work when they need to (the way there, plus a margin of their own of
two to fifteen minutes), leave over some twenty minutes at the end of the day rather than on the stroke, and come
out of a door one after another. Many who work through midday go out for lunch between 11:50 and 13:00. Those with
nothing to get up for stay up later and sleep in. Family who have time come along to the shops, the park or a
meal, and small children walk to school with a parent or an older brother or sister. Everybody has a walking pace
of their own (adults about 1.35 m/s, give or take 0.15; children, the old, the tired and the downhearted slower;
the frightened and people in the rain faster).

## On the street

![Lunchtime at a restaurant: someone climbs the steps, others talk outside or wait for the bus](images/residents_steps.jpg)

Now and then people go out for no errand at all: a walk round the streets near home, more often in the morning, in the
evening and for the retired, seldom in the rain. They climb the steps to a door and stand clear of them. How many stand
about outside a place depends on how wide its front is. Setting the clock puts everyone where that hour of the day
finds them, also half way along a walk.

People come out of a door onto the open ground in front of it, never into a wall: `front` of each place is checked
against the buildings and the carriageway. From there they follow the **pavements**: sidewalks, corners and
crossings from the road network (`road_network_build`), or the same worked out from the architect's roads when
there is no network. They cross at crossings, wait at the kerb for the walk signal, look for cars where there are
no lights, keep to the right, queue behind the slower or step past them, and walk beside the people they are with.
See [NAVIGATION.md](NAVIGATION.md#crowds-on-pavements).

What a resident is doing decides what can be seen of it (`query_residents` shows it as `doing`):

| Doing | Who and where |
| --- | --- |
| talking | twos to fours in a ring, facing in, taking turns to speak; with someone they know if they can |
| sitting | on real benches near by |
| queueing, window shopping | along the front of shops and places to eat |
| on the phone, eating, leaning | outside where they work, eat or shop |
| working | builders, farmers and gardeners in the open; guards at the door |
| playing | children in parks, and in front of the school at break and lunch |
| performing, cheering, arguing, watching | city events (below) |

Most people at an indoor place stay indoors; a share that depends on the place, hour and rain is outside. Idle
clips change now and then and start at a different point for each person. The nearest eight turn their heads to
whoever is speaking, to the show, or to the player passing by. Every stance names clips in order of preference
(`idle_talk`, `idle_phone`, `sit_idle`, `consume`, `fix_kneel`, `crouch_idle`...) and falls back to `idle` or `walk`
when the model does not have them; sitting without a clip uses the seated pose layer.

### What they have with them

Umbrellas, bags, cups and phones follow from who somebody is, where they come from, the weather and the year of their town
(`src/population/things.rs`); nothing of it is saved.

| Thing | Who |
| --- | --- |
| umbrella | about 70% of adults in heavy rain, fewer in a drizzle or in the 19th century, nobody before 1780; whoever walks close beside its owner shares it. Distant figures have them too |
| backpack, shoulder bag, handbag, briefcase | about half of the adults and most pupils and students, always the same one; none on duty |
| shopping bag (a basket before 1900) | most who come from a shop, some who stroll |
| parcel | a few on their way home |
| coffee | from 1990: most in the morning, some at lunch, many who eat outside |
| phone | from 1995 to call, from 2008 to look at: about one in six who walk, most who wait. The young more, the old less |

They are drawn and held by `src/carry/`, for any person with the generated skeleton: `data.carry` of an entity lists the
things, see [CHARACTER_STUDIO.md](CHARACTER_STUDIO.md#things-in-their-hands).

## Four levels of detail

Everyone is simulated all the time, at the detail their distance from the player needs:

| Tier | Who | What runs |
| --- | --- | --- |
| full | out of doors within `full_m` (140 m), the nearest `max_full` (100) | an entity on the pavements that looks round ten times a second, sight and hearing, reactions |
| near | out of doors within `near_m` (450 m), the next `max_near` (300) | the same walk, looking round three times a second |
| figure | out of doors within `far_m` (700 m), beyond the number of bodies | drawn as a simple walking figure (some 700 triangles, instanced), at most 3,000 |
| district | everyone else within `remote_m` (4 km) | which building they are in or which trip they are on, decided by needs four times a second |
| remote | further away | the same, stepped every half hour of game time |

People indoors have no entity; they appear at the door when they come out. Moving between tiers is seamless: the
trip carries on from where the entity was. Entities are tagged `resident`, `resident:<id>` and `lod_transient`
(never saved; they are made again after loading). When the clock is set by hand, everyone's last three hours are
lived again so that people are where that time of day would have them.

### Bodies

`mesh: "generated"` (the default) dresses residents as Character Studio people: by sex, age, skin tone, everyday
clothes in four variants, uniforms for people at work (police, nurse, builder, kitchen, shop, farm, overalls,
office, fire), better clothes for the well-off and coats in winter. Models are made one at a time in the background,
for the people nearest the player first, and cached in `characters/cache/`. Until one is ready, a resident wears
the closest one there is (same sex, never a child's for a grown-up), or is not shown if there is none yet; they
change clothes only when more than 55 m away. At most 48 different models are made: a crowd model is a few megabytes
of vertices, clips and textures, so that is a bound on memory however many people live in the city.
Those bodies are light ones, made to be seen in a crowd. The six residents nearest the player within 8 m wear the same
person's `standard` body instead (also made in the background; at most 16 are kept) and go on with their step or gesture
in it; from 11 m on they are light again. It is left out where `animated_vertex_budget` has no room for it.
`set_population {mesh: "characters/person.glb", walk_clip, idle_clip}` uses one model for all, `mesh: "cylinder"`
the old stand-ins.

## Seeing, hearing and reacting

A stimulus is anything that can be seen or heard: `gunshot`, `explosion`, `fight`, `accident`, `crash`, `fire`,
`scream`, `theft`, `near_miss`, `bumped`, `siren`, `argument`, `music`, `performance`, `celebration`, `parade`,
`fireworks`, `gift`, `help`, or any word a game uses. Each kind has a threat level, whether someone is hurt, how it
feels and how far it carries (a gunshot 450 m, an explosion 900 m, an argument 25 m).

Where they come from:
- `population_stimulus {kind, position?, intensity?, radius?, by?}` from an agent or game;
- scripts: `emit("gunshot", "x,z")` or `emit("gunshot", "x,z,player")`;
- the engine by itself: vehicle crashes (`vehicle_damage`), hard hits of dynamic objects (`entity_hit`), the player
  driving fast past pedestrians (`near_miss`) or barging into them on foot (`bumped`);
- city events (below).

A resident **perceives** it by sight (60 m by day, 25 m at night, within a 160 degree field of view for those with
an entity) or by hearing (the kind's radius, muffled by walls indoors). Then they **feel** it (fear, arousal,
mood, anger at whoever did it), **remember** it (one memory per event: what, who, where, how strongly, good or
bad) and **react**, chosen by a small behaviour tree weighted by their personality:

    selector
    ├─ threat and afraid enough        → FLEE: jump, then run 60-150 m along the streets, each their own way, and
    │                                    look back, crouch or phone from there (stay in if indoors), then home;
    │                                    the most fearful a little way off freeze and crouch where they are
    ├─ someone hurt, caring and brave  → HELP: run to it
    ├─ pleasant (music, a parade)      → ENJOY: join the ring round it, about 0.9 m between people
    ├─ curious and not afraid          → WATCH: a ring further back (7 m, up to 17 m from something dangerous)
    └─ IGNORE: carry on, but remember  (a loud noise still makes them stop and turn to it)

Someone the player runs into stumbles and turns to look at them. Sound takes its time: those further away react
later.

Conscientious witnesses of serious things also **report** them (`witness_report` events), which brings the
emergency services.

## Reputation

What the player does changes what the people who saw it think of them (`opinion_of_player`, -1 to 1): a fight or
reckless driving lowers it, a gift or help raises it. Friends who spend time together pass it on: a resident's
memories of the player rub off on friends who trust them. `reputation {district?}` gives the average opinion and
a standing (feared, distrusted, unknown, liked, admired) for the whole population and each district, how many
people remember something the player did, how many are hostile, and what crowds did recently.

## City events

A director rolls for events every game hour, from the clock, the weather and the population, so the city does
things when the player is not on a mission:

| Event | When and where | What happens |
| --- | --- | --- |
| argument | two people out at the same place, the angriest or least agreeable | both get angrier and dislike each other (rivals); passers-by watch |
| performance | evenings, at a park, square or shopping street | a busker, magician, jazz trio, dancers on open ground; up to 40 of the people about stand round them |
| match | weekend afternoons at a sports ground | fans who like sport go; cheering |
| celebration, fireworks | public holidays (every four weeks), midday parade and night fireworks downtown | revellers come from up to 3 km |
| closure | 06:00, about 3% of shops and bars | closed for the day; people go elsewhere |
| construction | working days 07:00 to 15:30 at construction sites | building work you can hear |
| weather | heavy rain | parks and squares empty |
| accident | likelier at rush hour, along someone's drive | an accident; responders come |
| emergency | witness reports of serious things, accidents, fires | the nearest on-duty police officers, nurses and firefighters (from the population, at work now) run or drive there |

`trigger_event {kind, position?, hours?}` starts one now, on the nearest open ground; `people` says how many take
part, which depends on who is around (nobody, in an empty street at night). `set_population {events: false}` turns them off;
`event_rate` makes them rarer or more common.

## Settings

`set_population {enabled, full_m, near_m, far_m, max_full, max_near, remote_m, mesh, walk_clip, idle_clip, events,
event_rate}`; `population_info` shows them. They are saved with the population.

## Performance

Measured with `population_info` (`cost_ms`) in a four-district city of 1,750 residents on a 4-core cloud machine without
a GPU, 30 to 70 of them embodied near the player: 0.04 to 0.09 ms a frame on average. The worst single frames took 2 to
6 ms, the longest while the camera jumped to another part of town. In the same runs (morning, noon and evening, 796
positions) nobody stood inside a building or on the carriageway away from a crossing. Remote residents cost one step
per half hour of game time. Pathfinding is limited to three new routes per frame (shared with other
NPCs).

In a big city only those near the player are looked at all the time, everyone else when what they are doing ends. Measured
in the 300,000 people city (`plan_city {describe: "a modern coastal city", population: 300000}`), standing downtown, on
the same machine:

| Hour | Bodies | Walking figures | Cars driving | Residents, ms a frame | Worst frame, ms |
|---|---|---|---|---|---|
| 8:24 | 400 | 5,400 | 2,000 | 2.3 | 19 |
| 12:36 | 384 | 2,300 | 2,000 | 2.1 | 15 |
| 17:24 | 400 | 7,800 | 2,000 | 3.3 | 21 |
| 23:30 | 149 | 70 | 1,140 and falling | 1.0 | 11 |

The worst frames are those in which it is decided who of the 90,000 people within reach is seen (four times a second,
usually 4 to 5 ms). When the clock is moved by hours, one frame of about a second puts everyone where they would be.
Traffic takes 2 to 5 ms a frame on top.

`screenshot` waits for the people when the camera or the clock has just jumped, so a picture of another street is not
empty.

## Not done yet

- Doors do not open for residents: they appear and disappear at the threshold.
- Residents' car trips are only simulated; the cars on the road belong to the traffic system.
- Benches are the only seats residents use outdoors; cafe tables have none yet.
- People indoors are not drawn inside the furnished interiors of the building distance tiers.
- Conversations are not generated; memories and opinions are there for a dialogue system to read.
