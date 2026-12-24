# Destruction: trees, objects and buildings

What can break depends on the game. Each game picks a **destruction profile** and can change any of its
settings. **Trees** are chopped, felled, cut into logs, rot and grow back. **Objects** (crates, windows, fences,
lamp posts, signs, anything of a known material) shatter, splinter, crumble or topple. **Buildings** lose walls,
floors and roofs, and come down when what held them up is gone. **Explosions** do all of it at once. Digging and
rocks come later (see [the plan](#what-comes-next)).

## Contents

- [Profiles](#profiles)
- [Playing: the axe](#playing-the-axe)
- [How hard a tree is to fell](#how-hard-a-tree-is-to-fell)
- [What happens when a tree falls](#what-happens-when-a-tree-falls)
- [How cut trees are remembered](#how-cut-trees-are-remembered)
- [Objects](#objects)
- [Buildings and collapse](#buildings-and-collapse)
- [Explosions](#explosions)
- [How broken things are remembered](#how-broken-things-are-remembered)
- [What it costs](#what-it-costs)
- [Tools, console commands, script functions and events](#tools-console-commands-script-functions-and-events)
- [Settings](#settings)
- [Limits](#limits)
- [What comes next](#what-comes-next)

## Profiles

| Profile | For | Trees | Effort | Debris | Stumps and logs | Regrowth |
| --- | --- | --- | --- | --- | --- | --- |
| `static` | exploration, flight, walking games | never break | | | | |
| `light` (default) | RPG, adventure | chop and fell (tools, melee, blasts, vehicles, scripts) | 3 to 4 swings for a 30 cm pine, about a dozen for a big oak | lies whole 45 s, then logs | rot away after 1 game day | never |
| `survival` | survival, crafting, colony | every cause | 6 swings for a 30 cm pine, 30 to 40 for a big oak | 2 min, then logs | stay | after 7 game days |
| `sandbox` | physics sandbox, "simulation of reality" | every cause | realistic: about 100 swings for a 30 cm pine | 10 min | stay | never |
| `warfare` | shooters, tanks, artillery | every cause | half of realistic | 5 min | stay | never |
| `arcade` | casual, kids | every cause | one hit | 5 s, no logs | rot after about an hour | after 1 game day |

Objects and buildings follow the same profiles:

| Profile | Objects (`prop_effort`) | Buildings (`building_effort`) | Pieces at once (`debris_max`) |
| --- | --- | --- | --- |
| `static` | never break | never break | 0 |
| `light` (default) | 0.6 of the real energy | 1.0 | 150 |
| `survival` | 0.8 | 1.0 | 200 |
| `sandbox` | 1.0 | 1.0 | 400 |
| `warfare` | 0.8 | 0.7 | 500 |
| `arcade` | any touch | 0.25 | 80 |

    autbot call set_destruction '{"profile": "survival"}'
    autbot call set_destruction '{"effort": 0.2, "regrow_days": 3}'    # change fields of the active profile
    autbot call describe_destruction                                    # every profile and the wood model

Console: `destroy survival`. Scripts: `destruction_profile()` reads it. The profile is saved with scenes.

## Playing: the axe

**Left mouse button** swings the axe (while you are playing with the mouse captured). It hits the tree you face
within `swing_reach` (2.6 m). Each swing puts `swing_energy` (120 J, a strong swing) into the cut and the console
shows how far it is: `chop: maple 44% cut`. When the cut is through, the tree falls **away from you**.

Swing at a tree that lies whole and you cut it into logs at once. Console `swing` does the same as the mouse
button; `fell` drops the tree in front of you at once.

The same swing works on objects and walls: whatever breakable thing is nearest in front of you takes the
120 J. A crate takes a few swings, a brick wall a couple of dozen (`crate: 33% broken`). The axe comes down in an arc, so what stands below eye level is struck too.

## How hard a tree is to fell

Damage is energy in joules. A tree falls when the energy put into its cut reaches:

    energy = pi r_ref^2 x 0.7 x 250 kJ/m^2 x (r / r_ref)^size_exponent x hardness(species) x effort

- **250 kJ/m^2** is the energy per square metre of section it takes to chop softwood across the grain. It is
  calibrated on felling times: a practised axeman needs about a hundred 120 J swings for a 30 cm pine.
- **0.7**: the felling notch and the back cut go through about 70 % of the section; the hinge breaks.
- **r** is the trunk radius of that tree (species size times its scale); **r_ref** = 0.15 m (a 30 cm trunk).
- **size_exponent** 2 is the real cut area: a trunk twice as thick takes four times the work. Games soften it:
  1 grows with the diameter, 0.5 gently, 0 makes every tree the same.
- **hardness** relative to pine, after Janka hardness: oak and beech 1.6, maple 1.5, birch 1.3, larch 1.2,
  spruce and fir 0.8, dead snags 0.7, acacia 2.0, baobab 0.35, banana 0.15. `describe_destruction` lists all.
- **effort** is the profile's multiplier: 1 realistic, 0 one hit.

## What happens when a tree falls

1. **The stump** replaces the tree at once: the stump mesh scaled to the trunk and sunk so its top is at the cut
   (40 cm to 1 m up, thicker trunks higher). Thin trees, cacti, yuccas and bamboo leave none.
2. **The fall** is a hinged rod: angular acceleration `3 g sin(theta) / (2 L)`, with `g` from the body's mass and
   the `gravity_scale` setting, `L` the tree's height. A 25 m tree takes about 4 to 5 s on Terra and its crown
   lands at up to `sqrt(3 g L)`, 27 m/s on level ground. Lower gravity, slower fall. It lands on the ground or floats on water,
   the trunk and the crown each needing room, bounces once and comes to rest. Uphill ground stops it early.
3. **It lies whole** for `debris_seconds`. The falling and lying tree is the same photoreal tree as before, drawn
   in a slot of its own with a turned transform (32 such slots; when they run out the oldest lying tree is cut up).
   On the way down it meets the world: it hangs up on a house or on a tree its own size, takes smaller trees along (at
   most three in a row), throws crates and dents cars (src/treefall.rs).
4. **It is cut into logs**: up to 4 logs along the clear trunk below the crown (60 % of the height for conifers,
   45 % for broadleaves), each resting on the ground with the slope. Small trees leave none; `logs: false` leaves
   none at all.
5. **Later**: stumps and logs rot away after `stump_days`, and after `regrow_days` the tree stands again.

`clear_area` skips the falling: every tree in the circle turns into a stump (or stumps and logs, or nothing) at once.

## How cut trees are remembered

The forest is generated from the planet's seed whenever an area streams in, and thrown away when you leave.
A cut tree is kept as a small record: the body, the tile, the tree's position in the tile (5 cm steps), its
species, its state (`damaged`, `felled`, `gone`), the cut so far, the stump and the logs. Every tile the forest
generates has its records applied, so a stump and its logs are still there after you fly 50 km away and back,
and after a save and a load. The records are the only thing saved: everything else regenerates from the seed.

If the world at that spot is generated differently later (a new seed, other biomes or flora), a record whose
species no longer stands there is ignored.

Scenes store them under `destruction`:

    "destruction": {
      "cfg": {"profile": "light", "trees": true, "effort": 0.035, ...},
      "changes": [
        {"body": "Terra", "tile": [0, 2, 1311, 1720], "q": [-142, 380], "arch": 0, "species": "oak",
         "state": "felled", "damage": 4890.3, "hp": 4890.3, "time": 34336.6, "cause": "tool",
         "stump": {"pos": [-7.1, -0.62, 19.0], "packed": 1342275606}, "logs": [{"pos": [...], "packed": ...}]}
      ]
    }

Trees that are still falling or lying whole when a scene is saved are saved as the logs they would become.

## Objects

Damage is energy in joules, whoever deals it: `hit_entity` (src/breakables) is the one door for axes, bullets,
cars, falling things and blasts. Damage adds up in `data.break_damage`. Below the threshold nothing shows; at it the
thing breaks.

    energy to break = toughness (J/m^2) x section x prop_effort

The **section** is the area that has to be cut to part the thing: thickness times width, at most 2 m of it (a wall
is breached, not sawn through from end to end). Hollow things count the walls of one side (a crate is broken when one
side is stove in), posts their tube all the way round.

| Material | Toughness | Breaks into | Example (real energy) |
| --- | --- | --- | --- |
| glass | 3 kJ/m^2 | small shards | a 1.2 x 1.4 m window: 22 J |
| plaster | 2 kJ/m^2 | chunks | |
| brick | 5 kJ/m^2 | chunks | a 22 cm garden wall: 2.2 kJ |
| stone | 12 kJ/m^2 | chunks | |
| plastic | 20 kJ/m^2 | chunks | |
| concrete | 25 kJ/m^2 | chunks | a 1 m block: 25 kJ |
| wood | 50 kJ/m^2 | splinters along the grain | a 0.8 m crate: 720 J |
| metal | 1 MJ/m^2 | shears at its foot and falls whole | a 6 m lamp post: 1.8 kJ |

The numbers are the energy impact tests take per area of section, which is far more than the bare surface energy of a
crack.

**What a thing is made of** comes, in this order, from `data.breakable`, its `material`, and what its tags, name,
`data.feature` or model file say it is (crate, barrel, bench, fence, window, street_light, sign, bin, statue...). Things
that say nothing do not break; nor do trees (see above), roads, people, animated models, solid steel thicker than
12 cm or solid blocks over 60 m^3. `breakable_info {id}` tells for one entity. Set your own with:

    autbot call update_entity '{"id": 12, "data": {"breakable": {"material": "glass", "energy": 40, "pieces": 12}}}'

`breakable` is `false`, `true` or `{material, energy (J), pieces, on_break, hollow (wall thickness, m)}`; `on_break`
is `fragments`, `topple`, `vanish` or `lifecycle` (enter the damaged state of the entity's lifecycle, which mends
later; the default for entities that have one).

**Pieces.** The thing is cut into convex cells that fill it exactly, so volume and mass are kept: finer near the
blow, prisms through a thin sheet, long splinters along the grain of wood. Crates and barrels are cut as the
boards they are made of, kit props and glTF models as their separate parts. The cut depends only on the entity and
the blow, so it is the same every time. Pieces are ordinary dynamic entities (tag `debris`) with their own meshes
and hulls, the speed the thing had, and the push of the blow spread over them, most near where it landed. Pieces
under 8 cm (12 cm for glass) are particles. A wall longer than 4 m is breached where it is struck: what is left on
either side stays standing. A fence loses the posts and rails near the blow.

**The budget.** At most `debris_max` pieces lie about. Past it the oldest sink into the ground, and every piece
goes after `debris_seconds`. Once all have come to rest they are frozen and cost nothing until something breaks near
them.

## Buildings and collapse

An architect building is **one entity** with one mesh, which is what makes towns cheap. The first blow that gets
through a wall opens it into **parts**: one bay of wall (about 4 m) per storey and side, a floor slab per bay and
storey, columns in deep buildings, one roof part per bay, and the foundation; at most 260, with bigger bays in bigger
buildings. The parts are cut out of the building's own mesh, so nothing changes until something is missing.
Below that threshold a building only collects damage, per spot: blows more than 3 m apart do not add up.

`plan_building` buildings and furnished interiors are separate walls, floors and furniture already, and are used as
they are.

Every structure has a **support graph** of its parts. A part stands if there is a path of load-bearing parts from it
to the ground. Standing on something is free; hanging off the side of something costs the distance, up to the span of
the material (concrete 3.5 m, wood 3 m, brick 1.2 m). Weights go down the same paths.

- A part with no path left **falls**: it turns into a rigid body, up to 10 every tenth of a second, lowest first.
- A part that carries more than 2.5 times what it carried in the intact building (and more than its material bears)
  **gives way** after a third of a second, which moves its load to its neighbours: that is how a collapse spreads.
- What was held up by nothing the graph could see in the intact building stays until 40 % of the building is gone.
- Falling parts break when they land, and half their energy goes into what they land on.

One missing bay leaves a house standing; losing the ground floor brings it down.

**Towns.** The parts belong to the plan that built the building (`clear_settlement` removes them), are hidden with
their block at a distance, and the block's merged proxy is redrawn without the building. An opened building has no
furnished interior any more. Its parts stream in and out with their cells like any entity.

## Explosions

    autbot call explode '{"position": [120, 34, -40], "energy_kg_tnt": 10}'

The blast wave is Kinney and Graham's fit for TNT with **Hopkinson-Cranz scaling** (the same pressure at the same
distance over the cube root of the charge; a charge near the ground counts 1.8 times; thinner air weakens it). What
breaks and moves things is its impulse: a panel of area A and mass m struck by impulse i gets `(i A)^2 / 2 m` joules,
never more than its share of the charge.

| Charge | Like | Windows break to | Brick walls breached to | Overpressure at 10 m |
| --- | --- | --- | --- | --- |
| 0.2 kg | hand grenade | 4 m | 0.7 m | 5 kPa |
| 1 kg | small satchel | 17 m | 2 m | 13 kPa |
| 10 kg | large satchel | 78 m | 6.3 m | 49 kPa |
| 100 kg | car bomb, aircraft bomb | 360 m | 21 m | 276 kPa |

(`light` profile, open ground, 1 m above it.) The front spreads at its own speed, faster than sound close in, so far windows go a
moment later. Walls and hills in the way let 35 % through, each; a wall that has just been blown out stops nothing. A
blast breaks objects and building parts, blows the glass out of buildings that stand, fells trees away from it, throws
loose bodies, cars (soft-body cars node by node, the near side hardest) and people (rag dolls above 1.5 m/s), and hurts
them from 15 kPa on when the game uses combat. Explosions and shots of the game's own weapons (`weapon_fired`,
`explosion` events) do the same to the world. `static` lets blasts push but not break.

![A brick terraced house brought down by 2.5 kg of TNT at its corner; the neighbours stand, their windows are out](images/destruction_house.jpg)

## How broken things are remembered

What broke is kept as it was (the whole entity) with when and why. `restore {x, z, radius | all}` puts it back and
takes its pieces and parts away. Scenes save the records under `breakables`, with the limits of opened buildings;
pieces are saved as the entities they are. Undo works for what the tool call itself broke; what fell in the frames
after it is brought back with `restore`. At most 8,192 records are kept, and none for streamed interiors, which are
made anew each time.

## What it costs

Measured on a shared 4-core machine without a GPU (release-like `fast` build):

| What | Time |
| --- | --- |
| nothing broken, or all debris at rest | 0.01 ms a frame |
| a brick wall into 14 pieces, with their meshes | 0.2 ms, once |
| opening a two-storey house (4,600 vertices, 39 parts) | about 3 ms, once |
| cutting up an eight-storey block (54,000 vertices, 226 parts) | 17 ms, on another thread while the blast's front is on its way |
| opening it once it is cut | 3 to 8 ms, once |
| working out what still stands (226 parts) | 0.1 ms |
| 100 kg in a town of 1,265 buildings | the whole simulation takes 5 ms in the middle frame of the next few seconds, 72 ms in the worst |
| 1,000 kg there | 25 ms in the middle frame, 75 ms in the worst |

A blast stops starting new work after 3 ms of a frame and goes on in the next one, but a building is opened in one go.
A building that is not cut up yet when the front arrives falls a few frames late instead of holding the picture up.
Physics of the pieces comes on top while they move. For at most a few seconds after a big collapse a quarter more
pieces than `debris_max` may be seen while the oldest sink away; those are no longer bodies.

`describe_destruction` returns the time the breakables took in the last frame and the most since the start
(`state.things.ms`, `ms_max`).

## Tools, console commands, script functions and events

| Tool | What it does |
| --- | --- |
| `set_destruction {profile?, ...fields}` | Pick a profile and/or change fields. |
| `describe_destruction` | The active profile, every profile, causes, the wood model and hardness per species, counts. |
| `damage {x, z, radius?, energy?, cause?, direction?}` | Energy into the nearest standing tree's cut; it falls when through. Obeys the profile. |
| `fell_tree {x, z, radius?, direction?}` | Fell the nearest tree now, towards `direction` (yaw degrees; default downhill). Any profile. |
| `clear_area {x, z, radius, leave: stumps\|logs\|nothing}` | Remove every standing tree in the circle at once. Any profile. |
| `query_damage {x, z, radius}` | Cut, felled, falling, lying and gone trees, and damaged and broken things, near a spot. |
| `restore {x, z, radius \| all}` | Trees stand again as generated, broken things are whole again. |
| `hit_entity {id, energy?, point?, impulse?, cause?, break?}` | Joules into an object or a building; it breaks when it has taken enough. Obeys the profile. |
| `explode {position, energy_kg_tnt? \| energy_j?, radius?, effects?}` | An explosion. Obeys the profile (cause `blast`). |
| `breakable_info {id}` | Material, energy to break, how it breaks, mass, damage so far. |
| `swing` | The player's axe swing (the left mouse button). |

`x` and `z` default to where the player stands. Causes: `tool`, `melee`, `projectile`, `blast`, `vehicle`,
`fire`, `script`.

Console: `destroy [profile]`, `swing` (also `chop`), `fell`, `explode [kg] [metres ahead]` (where you look), `smash`
(break what you look at).

Scripts: `damage_tree(x, z, joules)`, `fell_tree(x, z, yaw)`, `clear_trees(x, z, radius)` (leaves stumps),
`hit_entity(id, joules)`, `explode(x, y, z, kg)`, `destruction_profile()`.

Events (`poll_events`): `tree_damaged {species, position, cut, cause}`, `tree_felled {species, position,
direction, height, cause}`, `tree_landed {species, position, crown_speed}`, `tree_limbed {species, position,
logs}`, `tree_regrown {species, body}`, `area_cleared {center, radius, trees, leave}`, `destruction_changed
{profile}`. Things: `entity_damaged {id, name, material, damage,
position, cause}`, `entity_broken {id, name, material, how, position, cause, pieces, mass, part, building}`,
`building_damaged {id, building, position, parts, cause}` (opened into parts), `windows_broken`, `collapse_started
{building, parts_loose}`, `collapse_finished {building, parts_fallen}`, `explosion {position, kg_tnt, radius}`,
`vehicle_blasted`, `blast_felt`. A crafting or score system can be built on these without engine changes.

Example: an agent clears a building site and fells one tree for show.

    autbot call set_destruction '{"profile": "survival"}'
    autbot call clear_area '{"x": 120, "z": -40, "radius": 25, "leave": "logs"}'
    autbot call fell_tree '{"x": 150, "z": -40, "direction": 90}'
    autbot call step '{"seconds": 6}'
    autbot call poll_events '{"types": ["tree_felled", "tree_landed"]}'

## Settings

`set_destruction` fields (all saved with scenes):

| Field | Meaning |
| --- | --- |
| `profile` | the profile the other fields started from |
| `trees` | trees can be damaged at all |
| `props`, `buildings` | objects, and buildings, can break at all |
| `causes` | which causes may break things |
| `prop_effort`, `building_effort` | multiplier on the real energy to break an object, a part of a building |
| `debris_max` | most pieces lying about at once (0: only dust) |
| `effort` | multiplier on the real energy to fell: 1 realistic, 0 one hit |
| `size_exponent` | how effort grows with trunk size: 2 real (cut area), 1, 0.5, 0 |
| `swing_energy` | joules per axe swing (120) |
| `swing_reach` | metres the axe reaches (2.6) |
| `debris_seconds` | a felled tree lies whole this long, then becomes logs (0: until its slot is needed); pieces of broken things go after it |
| `logs` | felled trees leave logs |
| `stump_days` | game days until stumps and logs rot away (0: never) |
| `regrow_days` | game days until the tree grows back (0: never) |

Game days follow the one simulation clock, so with `day_length_minutes: 20` a week of regrowth takes 140 minutes.

## Limits

- Bushes, saplings, ground cover, rocks and deadwood do not break yet.
- No visible notch while a tree is being cut; the console shows progress.
- A falling trunk knocks the player aside and a lying one blocks him; whole lying trees do not roll (logs do, when hit).
- Falling trees do not hit each other, the player or entities, and do not knock down other trees.
- The support graph is a rule of thumb, not a stress analysis: it knows spans and loads, not bending or torsion, and a
  building never leans before it falls. Arches, domes and halls are walls and roof parts to it, without inner floors.
- A part of a building collides as its box until it is broken into pieces.
- Things do not show damage before they break. Metal sheets fall whole, they do not bend.
- Cars, heavy falling things and other modules have to call `hit_entity` themselves.
- Agent-placed `tree:<species>` entities are not choppable; delete them with `delete_entities`.

## What comes next

The full plan, with every object class and phase, is in the project's design doc "Destructible world: plan and
options". Still to do: rocks and deadwood (mining), fire that spreads, digging and craters.
