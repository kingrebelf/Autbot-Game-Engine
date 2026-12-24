# Destruction: trees you can chop, fell and clear

What can break depends on the game. Each game picks a **destruction profile** and can change any of its
settings. Phase 1 covers trees: chopping with an axe, felling, stumps, logs, rot and regrowth. Rocks, props,
glass, building parts, vehicles and digging come in later phases (see [the plan](#what-comes-next)).

## Contents

- [Profiles](#profiles)
- [Playing: the axe](#playing-the-axe)
- [How hard a tree is to fell](#how-hard-a-tree-is-to-fell)
- [What happens when a tree falls](#what-happens-when-a-tree-falls)
- [How cut trees are remembered](#how-cut-trees-are-remembered)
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

## Tools, console commands, script functions and events

| Tool | What it does |
| --- | --- |
| `set_destruction {profile?, ...fields}` | Pick a profile and/or change fields. |
| `describe_destruction` | The active profile, every profile, causes, the wood model and hardness per species, counts. |
| `damage {x, z, radius?, energy?, cause?, direction?}` | Energy into the nearest standing tree's cut; it falls when through. Obeys the profile. |
| `fell_tree {x, z, radius?, direction?}` | Fell the nearest tree now, towards `direction` (yaw degrees; default downhill). Any profile. |
| `clear_area {x, z, radius, leave: stumps\|logs\|nothing}` | Remove every standing tree in the circle at once. Any profile. |
| `query_damage {x, z, radius}` | Cut, felled, falling, lying and gone trees near a spot. |
| `restore {x, z, radius \| all}` | Trees stand again as generated. |
| `swing` | The player's axe swing (the left mouse button). |

`x` and `z` default to where the player stands. Causes: `tool`, `melee`, `projectile`, `blast`, `vehicle`,
`fire`, `script`.

Console: `destroy [profile]`, `swing` (also `chop`), `fell`.

Scripts: `damage_tree(x, z, joules)`, `fell_tree(x, z, yaw)`, `clear_trees(x, z, radius)` (leaves stumps),
`destruction_profile()`.

Events (`poll_events`): `tree_damaged {species, position, cut, cause}`, `tree_felled {species, position,
direction, height, cause}`, `tree_landed {species, position, crown_speed}`, `tree_limbed {species, position,
logs}`, `tree_regrown {species, body}`, `area_cleared {center, radius, trees, leave}`, `destruction_changed
{profile}`. A crafting or score system can be built on these without engine changes.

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
| `causes` | which causes may damage trees |
| `effort` | multiplier on the real energy to fell: 1 realistic, 0 one hit |
| `size_exponent` | how effort grows with trunk size: 2 real (cut area), 1, 0.5, 0 |
| `swing_energy` | joules per axe swing (120) |
| `swing_reach` | metres the axe reaches (2.6) |
| `debris_seconds` | a felled tree lies whole this long, then becomes logs (0: until its slot is needed) |
| `logs` | felled trees leave logs |
| `stump_days` | game days until stumps and logs rot away (0: never) |
| `regrow_days` | game days until the tree grows back (0: never) |

Game days follow the one simulation clock, so with `day_length_minutes: 20` a week of regrowth takes 140 minutes.

## Limits

- Trees only, so far. Bushes, saplings, ground cover, rocks and deadwood do not break yet.
- No visible notch while a tree is being cut; the console shows progress.
- A falling trunk knocks the player aside and a lying one blocks him; whole lying trees do not roll (logs do, when hit).
- Falling trees do not hit each other, the player or entities, and do not knock down other trees.
- Agent-placed `tree:<species>` entities are not choppable; delete them with `delete_entities`.

## What comes next

The full plan, with every object class and phase, is in the project's design doc "Destructible world: plan and
options". In short: phase 2 rocks, deadwood and props (baked chunks, mining, crates and fences); phase 3 blasts
and fire; phase 4 building parts with support-based collapse; phase 5 digging and craters.
