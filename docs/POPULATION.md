# Population: residents, daily life, reactions and city events

A town or city built by the architect (`plan_settlement`, `plan_city`) can be given its people. Every resident is
a person the engine keeps for as long as the world exists: a name, an age, a home, a job and its hours, family,
friends and coworkers, a personality, things they like, money, needs, a mood, memories and an opinion of the
player. They live their days by themselves whether or not the player is near, see and hear what happens around
them, react in character, tell their friends, and are saved with scenes and save games.

![Residents leaving an office tower downtown for breakfast, in the headless engine (stand-in figures)](images/residents_street.jpg)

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
  About 88% of working-age adults work; children go to the nearest school; over-67s are retired.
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
than 1.2 km) really takes.

## Four levels of detail

Everyone is simulated all the time, at the detail their distance from the player needs:

| Tier | Who | What runs |
| --- | --- | --- |
| full | out of doors within `full_m` (140 m), the nearest `max_full` (60) | an entity walking by pathfinding (`find_path`: roads, doors, stairs), predictive avoidance, sight and hearing, reactions |
| near | out of doors within `near_m` (450 m), the next `max_near` (120) | an entity walking straight from door to door, no pathfinding |
| district | everyone else within `remote_m` (4 km) | which building they are in or which trip they are on, decided by needs four times a second |
| remote | further away | the same, stepped every half hour of game time |

People indoors have no entity; they appear at the door when they come out. Moving between tiers is seamless: the
trip carries on from where the entity was. Entities are tagged `resident`, `resident:<id>` and `lod_transient`
(never saved; they are made again after loading). `set_population {mesh: "characters/person.glb", walk_clip,
idle_clip}` swaps the stand-in cylinders for a character model.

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
    ├─ threat and afraid enough        → FLEE: run away 70-120 m (stay in if indoors), then home
    ├─ someone hurt, caring and brave  → HELP: run to it
    ├─ pleasant (music, a parade)      → ENJOY: go and watch from a few metres
    ├─ curious and not afraid          → WATCH: stop 10-16 m away for a few minutes
    └─ IGNORE: carry on, but remember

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
| performance | evenings, at a park, square or shopping street | a busker, magician, jazz trio, dancers; people gather and enjoy it |
| match | weekend afternoons at a sports ground | fans who like sport go; cheering |
| celebration, fireworks | public holidays (every four weeks), midday parade and night fireworks downtown | revellers come from up to 3 km |
| closure | 06:00, about 3% of shops and bars | closed for the day; people go elsewhere |
| construction | working days 07:00 to 15:30 at construction sites | building work you can hear |
| weather | heavy rain | parks and squares empty |
| accident | likelier at rush hour, along someone's drive | an accident; responders come |
| emergency | witness reports of serious things, accidents, fires | the nearest on-duty police officers, nurses and firefighters (from the population, at work now) run or drive there |

`trigger_event {kind, position?, hours?}` starts one now. `set_population {events: false}` turns them off;
`event_rate` makes them rarer or more common.

## Settings

`set_population {enabled, full_m, near_m, max_full, max_near, remote_m, mesh, walk_clip, idle_clip, events,
event_rate}`; `population_info` shows them. They are saved with the population.

## Performance

The population costs little away from the player: 3,232 residents of a ten-district city, stepped four times a
second, plus 180 embodied walkers, ran inside the "sim npcs" timer of the headless cloud engine. Remote residents
cost one step per half hour of game time. Pathfinding is limited to three new routes per frame (shared with other
NPCs).

## Not done yet

- Stand-in cylinders until a character model is set; no animation blending or contextual actions (sitting,
  opening doors) yet: those come from the character and animation work.
- Residents drive only in the simulation; there is no traffic yet, so car trips have no vehicle.
- People indoors are not drawn inside the furnished interiors of the building distance tiers.
- Conversations are not generated; memories and opinions are there for a dialogue system to read.
