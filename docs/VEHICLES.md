# Vehicles: BeamNG mods with soft-body physics

The engine loads vehicle mods made for BeamNG.drive as they are (the `.zip` you would drop into BeamNG's
`mods` folder) and drives them with a soft-body simulation modelled on BeamNG's: every vehicle is point masses
(nodes) joined by springs (beams), stepped 2000 times a second. Panels dent, parts bend and snap off, tyres burst,
and the handling comes from the same tyres, suspension, engine and gearbox data the mod gives BeamNG.

Whether vehicles can be damaged, and how they handle, is a per-game choice: see [Physics profiles](#physics-profiles).

## Contents

- [Quick start](#quick-start)
- [Where mods are found](#where-mods-are-found)
- [What is read from a mod](#what-is-read-from-a-mod)
- [Physics profiles](#physics-profiles)
- [How the simulation works](#how-the-simulation-works)
- [Car-to-car collisions](#car-to-car-collisions)
- [Simulation levels](#simulation-levels)
- [Built-in traffic cars](#built-in-traffic-cars)
- [Rust API for traffic](#rust-api-for-traffic)
- [Driving](#driving)
- [Tools, console commands and events](#tools-console-commands-and-events)
- [Editing and tuning](#editing-and-tuning)
- [Saving](#saving)
- [Limits and what comes next](#limits-and-what-comes-next)
- [Testing](#testing)

## Quick start

1. Put a BeamNG vehicle mod (`.zip`) in the `mods/` folder beside the engine.
2. In the console: `cars` lists the models and their configurations, `car` spawns the first one in front of you,
   `drive` gets in (or press **V** next to it).
3. W/S throttle and brake (S at a standstill reverses), A/D steer, Space handbrake, **R** repairs the car and
   stands it up, **V** gets out.

As an agent:

    autbot call vehicle_list '{}'
    autbot call vehicle_spawn '{"model": "r34kovl", "config": "skyline gt-r l 2.6l mt", "paint": "bayside blue"}'
    autbot call vehicle_control '{"id": 1, "throttle": 1}'
    autbot call step '{"seconds": 3}'
    autbot call vehicle_state '{"id": 1}'

## Where mods are found

At start-up, and whenever `vehicle_list` runs, the engine looks in:

- `mods/` and `vehicles/` beside the engine (zips, unpacked vehicle folders, or folders of either);
- folders listed in the `AUTBOT_VEHICLE_MODS` environment variable;
- BeamNG's own user mods folder on Windows (`%LOCALAPPDATA%\BeamNG.drive\<version>\mods`), Linux
  (`~/.local/share/BeamNG.drive/...`) and macOS;
- a BeamNG installation (Steam library folders, or `BEAMNG_HOME`). Its `content/vehicles` holds the stock parts
  many mods borrow (common engines, gearboxes, tyres, brakes, textures). Without it the engine stands in generic
  parts for the missing ones and `vehicle_info` lists what was replaced.

`vehicle_mount {path}` mounts anything else: a zip, a vehicle folder, a folder of mods or a BeamNG install.

## What is read from a mod

| BeamNG file | Used for |
| --- | --- |
| `*.jbeam` (relaxed JSON) | parts and slots, nodes, beams (normal, anisotropic, bounded, support, pressured, hydros), triangles, torsion bars, slide nodes, rails, wheels and pressure wheels, flexbodies and props, powertrain devices, variables (`$name`), `nodeOffset`, `breakGroup`/`breakGroupType`, `deformGroup` |
| `*.pc` | configurations: which part goes in each slot, variable values, paints |
| `*.dae` | meshes (Collada); flexbody vertices are bound to their three nearest nodes and bent with them every frame |
| `*.materials.json`, `materials.cs` | materials, version 0 and 1.5: base colour maps and factors, paint masks (`instanceDiffuse`, colour palette maps), opacity, ambient occlusion, glass, chrome and lamps |
| `*.dds`, `*.png` | textures: colour sampled per vertex at up to 512 px, and drawn per pixel up to `texture_size` (normal, roughness, metal and unpainted colour maps) on GPUs with texture arrays, see [RENDERING.md](RENDERING.md#textured-materials-pbr-up-to-8k) |
| `info*.json` | model and configuration names |

Parts that are not in the mod are looked for in the other mounted content (the `common` vehicle first), as
BeamNG does, by an index of part names over every mounted vehicle. A wheel that is nowhere to be found is replaced by
the vehicle's own wheel nearest in size, with a tyre of the size its missing part's name gives. Meshes go the same way: a flexbody or prop mesh the model's own `.dae` files lack is found by its
node name in any `.dae` under `vehicles/common` (stock wheels sit in `common/wheels/wheels_collection/*.dae`,
tyres in `common/tires/tires.dae`, brakes in `common/disc_brakes.dae`), and the shared `*.materials.json` there
are read after the model's own. A Collada material binds to the definition whose `mapTo` names it, the newest
`version` first (stock cars keep an old version 0 entry beside the version 1.5 one); the JSON key is only a
fallback.

Doors, bonnets and boots in newer BeamNG cars are held shut by couplers (an `advancedCouplerControl`
controller naming a section with `couplerNodes`) rather than latch beams. A coupler whose two nodes meet when
the car is built starts latched: a stiff link that breaks at `autoCouplingStrength` with its `breakGroup`, after
which the car's own "pop open" beams swing the panel. `vehicle_spawn` reports how many as `latches`.

### Where flexbody meshes are put

BeamNG reads a flexbody's vertices as they are in the Collada file, without the transform of the node that
holds them, with the file's unit and up axis, and with the jbeam's `pos`, `rot` and `scale` on top. Content
does not always agree (vertices modelled about the node's origin, an up axis or unit the game ignores, an
option meant for another part), and a panel read the wrong way would be drawn metres from its nodes. So
every flexbody is checked against the box of the nodes of its groups: when more than a quarter of its
vertices lie outside it and another reading (with the node transform, without the unit or up-axis fix,
without the jbeam placement) fits at least twice as well, that reading is used. A flexbody whose groups'
nodes are far from most of its vertices (over a metre, with a node of the car three times nearer) is bound
to the car's nearest nodes instead, since vertices bound to far nodes magnify every movement of them and fly
off as soon as the car settles.

`vehicle_info` lists what the check found under `drawn.flexbody_placement` (mesh, part, Collada file, the
share of vertices outside the box as read and as drawn, the reading used, the jbeam pos, rot and scale, the
node's translation, vertices rebound, the largest bind coefficient) and `drawn.flexbodies_off_their_nodes`
in words; `vehicle_spawn` returns the counts `flexbodies_replaced` and `flexbodies_off_their_nodes`, and the
log has a warning per flexbody. A few vertices outside is normal (an engine's gearbox hanging behind its
nodes). `AUTBOT_FLEX_PLACE=raw` turns the correction off (BeamNG's reading only, still reported), `=node`
prefers the node transform.

## Physics profiles

    autbot call set_vehicle_physics '{"profile": "arcade"}'
    autbot call set_vehicle_physics '{"profile": "softbody", "damage_scale": 2, "grip": 1.1}'

| Profile | For | Damage | Handling |
| --- | --- | --- | --- |
| `softbody` (default) | driving and crash simulators | panels dent, parts bend and snap off, tyres burst | BeamNG's: tyres, suspension and drivetrain from the mod, ABS on, no traction control |
| `durable` | open-world games where cars are transport | none | the same as softbody |
| `arcade` | casual racing, kids | none | 35% more grip, traction control and ABS |
| `off` | games without cars | | vehicles are not simulated |

Every field can be changed on top of a profile: `damage`, `breaking`, `damage_scale` (multiplies the force it takes
to dent and to break), `grip`, `abs`, `tcs`, `auto_gearbox`, `steering_assist`, `ground_friction` (on top of the
surface's own grip), `aero` and `rate` (steps per second, 2000 like BeamNG). `describe_vehicle_physics` lists
them all. Console: `carphysics arcade`. The profile is saved with scenes, so a game's start scene carries its choice.

## How the simulation works

- **Nodes and beams.** Each beam is a spring and damper. Beyond its `beamDeform` force a beam yields: its rest
  length moves (a dent) and the yield force stays where it was (perfectly plastic), so crumpled metal stays
  crumpled instead of springing the car back. Past `beamStrength` it snaps; past `deformLimit` it tears.
  Breaking any beam of a `breakGroup` drops the whole group (a door, a bumper, a wheel), except beams marked
  `breakGroupType: 1` (a snapped halfshaft loses drive but keeps the wheel on).
- **The beam loop** (`beams.rs`) is laid out for the processor: blocks of four beams, each node's place and speed in one
  cache line, four beams at a time with AVX2 and FMA where the processor has them (checked when it runs; otherwise one at
  a time with the same results). A step only finds out which beams passed a limit; those few are dealt with singly.
  Wind, weight and the list of nodes near the ground are refreshed every 8 steps.
- **Stability.** An explicit 2000 Hz solver blows up if a node is too light for its beams. Each node has a budget
  of stiffness and damping; when its beams ask for more, only the stiffest are capped until the sum fits
  (`stability.rs`), so suspension springs, anti-roll bars and dampers keep the rates the mod gives them.
  A strong link keeps more than a weak one (the cap grows with the square root of the stiffness), and a softened beam
  yields when it stores the energy the stiff one would, so arms hold under full throttle and crashes still crumple.
- **Shock absorbers** (beams that only damp) are solved implicitly, in series with the rubber of their mounts
  (`dampers.rs`): full rate at suspension speeds, stable between nodes of a kilogram. `beamDampVelocitySplit`,
  `beamDampFast`, `beamDampRebound...` and `dampCutoffHz` count. Dampers never snap from speed alone; nodes are
  capped at 150 m/s.
- **Tyres** are rings of nodes held to the hub by beams, with pressure from the wheel's `pressurePSI`; the ground
  pushes on each node, and grip falls from static to sliding with the sliding speed as in BeamNG (`frictionCoef`,
  `slidingFrictionCoef`, `stribeckVelMult`, `stribeckExponent`, `noLoadCoef`, `loadSensitivitySlope`, `fullLoadCoef`,
  `treadCoef`; see "Grip by surface"). A tyre bursts when a tyre beam snaps or its volume collapses.
- **Engine** (`engine.rs`): the torque curve with its modifiers, friction and engine braking, idle control,
  rev limiter (time or rev-drop cut), stalling and starter; a **turbocharger** (spool, lag, wastegate, pressure and
  efficiency curves: 6 % torque per psi times the efficiency, after BeamNG's documentation), a **supercharger** and
  **nitrous**; coolant and oil heat; damage from over-revving, too much torque and overheating; fuel (off by
  default). `vehicle_state.powertrain` has boost, temperatures, damage and fuel, and the gauges show them.
- **Drivetrain** (`driveline.rs`): friction clutch (it slips, heats and fades) or torque converter with lock-up;
  manual, sequential, dual-clutch, automatic and CVT gearboxes, range box, electric motors with regeneration;
  differentials and split shafts open, LSD, viscous, locked, torsen, dually and active. The shafts are flattened
  into a plan once and solved every step without allocating. Torque reaches the wheel as forces on the hub nodes,
  reacted by the axle.
- **Brakes and aids** (`aids.rs`): pad and rotor heat with fade where the mod asks for it, bias, pressure delay; ABS per
  wheel at 100 Hz inside the solver, traction control, and stability control (`esc`, off in `softbody`).
- **What breaks with the body** (`deform.rs`): a `deformGroup` fires when one of its beams breaks or changes length
  by its `deformationTriggerRatio`. It holes the radiator or oil pan, kills the turbo, bends a shaft, cracks
  glass and puts lamps out; a device's `breakTriggerBeam` cuts it. `vehicle_state` lists `deform_groups_fired`; the
  names also arrive in `vehicle_part_broken` as `deform:NAME`, `shaft:NAME`, `leak:fuel`.
- **World:** the ground under each node (terrain, 1 m grid around the car; where an architect road is drawn above
  the terrain, on a bank or over a dip, its surface: see "Road decks" below), water (see "Things and water" below), air density
  and gravity from the planet, tree trunks (a hard hit fells the tree through the destruction system), and every
  entity with `collider: true` in its real shape (box, cylinder, sphere, a model's collision sidecar).

### Grip by surface

What a wheel stands on (`grip.rs`) comes from the drawn roads (asphalt, concrete, cobbles, gravel, dirt), and off them
from the biome, the slope, the wood and the snow that lies. The wetness of the last rain changes it: `rain` and
`wetness` do, in minutes, what they do to the look of the road. The rigid level uses the same numbers.

| Surface | Grip, dry | Grip, wet | Sliding, dry | Holds a rolling wheel back (N per N) |
| --- | --- | --- | --- | --- |
| asphalt | 1.00 | 0.72 | 1.00 | 0 |
| concrete | 0.97 | 0.68 | 0.97 | 0 |
| cobbles | 0.85 | 0.52 | 0.85 | 0.006 |
| rock | 0.88 | 0.62 | 0.85 | 0.012 |
| dirt | 0.70 | 0.48 | 0.76 | 0.02 (wet 0.05) |
| gravel | 0.62 | 0.60 | 0.72 | 0.012 |
| grass | 0.58 | 0.36 | 0.55 | 0.035 |
| sand | 0.55 | 0.60 | 0.66 | 0.10 |
| dead leaves | 0.50 | 0.32 | 0.48 | 0.03 |
| mud | 0.45 | 0.34 | 0.45 | 0.09 |
| snow | 0.30 | 0.26 | 0.33 | 0.04 |
| ice | 0.12 | 0.07 | 0.09 | 0 |

"Grip" multiplies the tyre's static friction and "sliding" its sliding friction, so on gravel, sand and snow a locked
wheel digs in and loses little, while on asphalt it stops worse than one on the edge of sliding. A slick
(`treadCoef: 0`) loses up to 40 % on loose ground and 24 % on a wet road. From 70 km/h standing water starts to lift the
tyres (aquaplaning). `ground_friction` and `grip` multiply all of it. `vehicle_state.wheels[].surface` names what each
wheel is on.

Wheels show it (`spray.rs`): smoke from rubber sliding on tarmac, spray on a wet road, dust, sand, snow and mud
on open ground, and the water itself in a ford, a flooded street or a marsh, more with speed, slip and depth.

### Things and water

- **Things** (src/coupling.rs, src/vehicle/bodies.rs). What stands or moves near a car is collected once a frame from
  a spatial index; its shapes are then tested against the car's nodes (and points inside its panels, for posts thinner
  than the gaps between nodes) in every solver step. Every push acts on both: a 60 kg crate is thrown, a 3 t boulder
  shoves the car, a 40 t block stops it. The **rocks, stumps, fallen trunks and logs of the forest** stop it too, in the
  shape they are drawn (src/stones.rs): a wheel climbs a low stone, a boulder bends the nose. Momentum is conserved to rounding, in full and rigid levels alike. Falling
  trees, lying trunks and logs, and `light` traffic count too. What gives way under the blow (a fence, a post, a
  window, a wall; see [DESTRUCTION.md](DESTRUCTION.md)) costs the car the energy it took to break and no more, in
  the step it breaks; what holds stops the car. Leaning on something is a load, not a blow, and does not wear it down. Events: `entity_hit {id, by, speed, energy_j, impulse_ns, position}`.

  ![A Skyline R34 goes through a wooden fence at 77 km/h (left) and a brick wall (right), which takes it down to 47 km/h, breaks its side windows and leaves the bricks beside the hole standing](images/vehicle_breaks.jpg)

- **Water** (src/vehicle/water.rs). Three compartments (engine bay, cabin, boot) keep air in and leak. A sedan floats
  for about 30 s, goes down by the nose, and lies on the bed. The engine stops when its intake is under water and stays
  stopped until `vehicle_reset` / repair; a 40 cm ford is no problem. `vehicle_state` has
  `water: {submerged, flooded, engine_drowned}`.

### Agents: stopping a car and reading its speed

With automatic gears a brake that is **held at a standstill selects reverse**, as the player's S key does, and the car
backs away under power. A headless engine goes on running between two calls, so a car left with `brake: 1` after a
crash may be found a long way off. To make it stand still use `vehicle_control {id, throttle: 0, brake: 0, handbrake: 1}`.
In `vehicle_state`, `speed_kmh` is the speed along the car's nose (negative backwards), `ground_speed_kmh` the speed over
the ground in any direction, and `reversing` says that it is driving backwards in a reverse gear.

## Car-to-car collisions

Vehicles collide with each other: soft-body cars crumple each other, and cars at the rigid level (below) take
part in the same way.

- **Scheme.** As in BeamNG, every collision node of one car is tested against the collision triangles of the
  other (the jbeam `triangles`), and the other way round, at every solver step (2000 a second). A triangle
  is a thin shell 5 cm thick on each side (`contact_radius`); a node inside it is pushed out on the side it
  came from. That side is remembered while the contact lasts, and found for a new contact from where node and
  triangle were one step earlier, so a node already past the middle of the shell is still pushed back, not
  through. At 2000 Hz a 100 km/h closing speed moves a node 1.4 cm a step: nothing tunnels below about
  200 m/s.
- **Forces.** A spring and damper tuned to the effective mass of the node against the triangle's three nodes
  (steady at the step rate for light and heavy nodes alike), Coulomb friction (`contact_friction`, 0.5), and
  a node deep in the shell loses its approach speed at once. They are applied as equal and opposite impulses:
  the node gets `+J`, the triangle's nodes `-J` shared by their barycentric weights, so momentum is conserved
  exactly. The beams of both cars take the load and dent as they would against a wall.
- **Coupling.** The engine used to advance each vehicle on its own for the whole frame. Now every frame:
  boxes round each car (grown by how far it can move in the frame) are tested pairwise; cars whose boxes
  overlap form an island. An island is stepped together, one solver step at a time for all its cars, with the
  contacts between them resolved after every step, so each car sees the other where it really is at that
  instant (exchanging snapshots once a frame would let a 100 km/h car move 46 cm into the other before
  anything pushed back). Cars alone in their island step through the whole frame on their own, and islands
  run in parallel on the CPU's cores, so the coupling costs nothing until cars are actually close. Inside a
  pair only nodes in the overlap of the two boxes are tested, against the other car's triangles binned in a
  small grid over that overlap.
- **Other levels.** A rigid car's "nodes" are its kept shape placed by its rigid transform; the velocity at a
  point comes from its linear and angular velocity and impulses go into those, with the rigid body's
  effective mass at the point. Soft against rigid and rigid against rigid use the same code. Light cars do not
  collide; they keep their distance on their path, and any car about to touch another is promoted to full
  first (see the policy).
- **Event:** `vehicle_collision {a, b, impulse_ns, closing_speed_ms, closing_speed_kmh, position}` once when
  two cars start touching (again after half a second apart).

Measured with two R34s (684 nodes, 4,111 beams, 407 collision triangles each) meeting head on at 50 km/h each
on flat ground: both fronts crumple (about 330 beams bent and 2 broken in each car, 68 and 71 kJ absorbed),
they come apart at about 1.2 m/s each (about 9 % rebound) and settle nose to nose. Momentum is conserved
to rounding in the unit tests.

## Simulation levels

Every vehicle runs at one of four levels, chosen per vehicle every frame:

| Level | For | What is simulated | Cost per car (R34) |
| --- | --- | --- | --- |
| `full` | the player's car, cars in or near a crash, a few close by | the soft body: every node and beam at 2000 Hz, dents and breakage | about 1.4 ms a frame* |
| `rigid` | nearby cars you might hit | one rigid body (mass and inertia from the nodes, the car's kept shape with its dents), a spring-damper suspension and tyre forces per wheel, the car's own engine, gearbox, differentials and brakes, contacts with the ground, trees, colliders and other cars | about 0.04 ms |
| `light` | ordinary visible traffic | a kinematic car on a path (bicycle model, acceleration, braking and cornering limits, slows for the car ahead), on the ground, drawn but not deformed | about 0.003 ms |
| `abstract` | traffic far away | position along its route and its speed only; not drawn | under 0.001 ms |

\* a full Skyline R34 (684 nodes, 4,111 beams) with an optimised build on a 2.1 GHz cloud processor core
(`step_cost_real_mod`); it was 2.8 ms before beams were worked out four at a time. A built-in car costs about 0.8 ms at full, 0.07 ms rigid, 0.005 ms light.

The rigid level drives on the car's own suspension: shortly after a car is spawned a **virtual rig** (`rig.rs`)
clamps its body in the background and pushes the wheels, about 1 s of CPU once per model and configuration, to
measure spring and anti-roll rates, damping, travel and steering lock. Until it is done, a
family car's values stand in. `vehicle_info.suspension_rig` has the numbers. Light cars roll and steer their wheels.

**Transitions keep the car's state, both ways.**

- full to rigid: the node positions in the car's own frame (right, up, back; origin at the centre of mass)
  are kept as its shape, dents and all; the rigid body gets the centre of mass's velocity and the angular
  velocity of the nodes (from their angular momentum, with each wheel's own spin taken out).
- rigid to full: the nodes go back to that shape, placed by the rigid transform, with the rigid motion as their
  velocity and each tyre's nodes spinning with its wheel, so the beams carry the loads they had and the tyres
  roll on. The car is lifted only if it would sit deeper in the road than the soft body did.
- rigid and light, light and abstract: position, heading, speed and progress along the path are kept;
  light eases away any height difference.

At 70 km/h an R34 switching full - rigid - full - light - full keeps its speed (no jump larger than the
throttle gives) and its height within a centimetre.

**The policy** runs every frame (setting `auto`, on by default):

1. Forced to full (whatever the budget): the car the player drives, cars that touched another in the last
   `collision_hold` seconds (5), and cars whose boxes, moving on as they are, would overlap within
   `near_time` (1 s). Cars passing in neighbouring lanes do not count.
2. A car someone is driving with `vehicle_control` (no path, pedals or steering set) is at least rigid.
3. By distance to the viewer (the camera): within `full_radius` (60 m) a car may be full, within
   `rigid_radius` (150 m) rigid, within `light_radius` (600 m) light, beyond it abstract if it has a path
   (light if not). `full_budget` (3) and `rigid_budget` (12) cars, nearest first.
4. Hysteresis: a car keeps a level until it is `hysteresis` (15 %) beyond the radius, and wins a budget place
   against a car up to 15 % nearer; it is not demoted again within `min_dwell` (1 s) of a change.
5. Pinned cars (`set_vehicle_level`) are left alone.
6. Cars whose own driver keeps them clear of each other (`LevelState::interact_only`, set on every traffic car)
   skip steps 1's near-collision rule against each other and step 3's rigid budget: they go physical only when a
   physical car that is not such a car (the player's, a parked mod car, a car someone drives with
   `vehicle_control`) is within 30 m plus 2 s of closing speed (then rigid), or in or just before a collision (then full, at most
   `crash_budget` (8) of them at once, nearest first, the rest rigid). Otherwise they stay light near
   the camera, where the traffic rules keep them apart.

The settings are part of the vehicle physics settings (`describe_vehicle_physics` shows them under `levels`)
and are saved with scenes.

### Road decks

Architect roads are drawn as their own meshes: a carriageway level across, never below the highest ground under it
and evened out along the road, so on a hillside or over a dip it stands above the terrain on a bank (up to a few
metres). Vehicles stand on the higher of the terrain and the drawn road (`vehicle/decks.rs`): the road meshes
(entities with `data.kit.r`) are rasterised once into a 1 m height grid (carriageway and sidewalks, not the banks),
rebuilt when a settlement is built or cleared or a scene is loaded. For a modern town of 8000 (893 road meshes)
that is 572,800 cells (about 2.3 MB) built in 250 to 280 ms on the CPU, once. Where two roads cross at different heights the upper one is kept. Before this, cars stood on the
terrain under such roads: drawn sunk into the road or tilted on the bank under it, and rigid ones slid down it and
stuck.

## Built-in cars

No mod is needed: `vehicle_spawn {model: "procedural", config: "sedan" | "estate" | "hatch" | "suv" | "pickup" | "classic" | "vintage" | "delivery" | "van" | "bus" | "omnibus"}` builds a car from a few
numbers (`src/vehicle/procedural.rs`). The same cars are the traffic.

![SUV, estate, pickup, van, town bus, a saloon of the 1950s and one of 1930](images/vehicles/kinds.jpg)

![A built-in sedan after a wall: folded bonnet, cracked paint down to the steel, burst side windows](images/vehicles/builtin_crash.jpg)

**They are soft bodies like the mods** (`procedural/frame.rs`, about 360 nodes and 2,200 beams; the small bus has some 390):

- A shell of floor, sills, frame rails and waistline that bends easily ahead of the windscreen and behind the cabin and
  holds round the people. At 56 km/h into a wall the nose gets 0.15 to 0.7 m shorter and the cabin under 8 cm.
- A bonnet on hinges and a latch, bumpers on brackets that fold and tear off (one side can hold while the other lets
  go), an engine block that does not crush, roof and pillars, bulkheads.
- Double wishbones with springs, two-stage shock absorbers and bump stops, a steering rack, twelve-spoke air-filled
  tyres, ABS, traction and stability control (theirs, whatever the settings say) and rear-wheel drive with five gears. The sedan does 0 to 100 km/h in about 12 s.

**What you see** is modelled round that frame: coachwork cut from curved surfaces with shut lines, seals and rolled
edges (`procedural/sheet.rs`, `coach.rs`; the town bus and that of the 1950s in `citybus.rs`, the car and the delivery van of 1930 in `vintage.rs`), a cabin (`fitout.rs`), wheels with tread, lettering and brake discs
(`rims.rs`). It has a material of its own (id 68, `car_surface` in `shaders/entity.wgsl`): paint with flakes under a
clear coat, moulded plastic, rubber, chrome, glass, number plates (each car its own), and road dirt.
Without ray tracing, what a smooth surface mirrors below the horizon is the lit ground and a dark skyline
(`ground_mirror` in `shaders/lighting.wgsl`), so a flank shows the dark line real paint has. In a town a ragged line of
trees and houses (`street_mirror`) stands over it, laid out in the world so that it slides over a car driving by.

- **Whole cars share meshes** (`procedural/models.rs`): a body and a wheel per kind in four levels of detail (about
  100,000 triangles up to 13 m, where you see into the cabin, 21,000 up to 34 m, 8,000 up to 85 m, 1,300 beyond),
  painted per instance and made in the background when first wanted. Near models go to the
  graphics card in pieces of 512 KB, one a frame (`Renderer::post_entity_mesh`); a simpler one stands in until then.
- **A bent car gets a mesh of its own** once its metal is bent by 2 cm or more, a tyre is flat or a lamp or pane is gone.
  Every vertex blends the movements of the eight nearest nodes (`src/vehicle/bend.rs`), so dents are smooth; crushed
  steel folds, its paint cracks to primer and bare metal, a bumper's to black plastic. Where a bumper has come off you
  see the beam, the radiator and its frame. `vehicle_reset` gives the shared meshes back.
- **Drivers** (`procedural/drivers.rs`): twelve bodies of the character generator, posed once in its `drive` clip and
  shared by all traffic cars within 13 m, where you see through the glass.
- **Lamps and glass** go with the metal round them (deform groups `glass_front`, `glass_rear`, `glass_left`,
  `glass_right`, `lamp_FL`, `lamp_FR`, `lamp_RL`, `lamp_RR`): the windscreen crazes and stays, the other panes fall
  out, the lamps go dark. Crumbs of glass, splinters and a pool of coolant stay on the road (`procedural/debris.rs`, the
  last 60 heaps).

**Switching it off** works as for mods: `set_vehicle_physics {profile}` with `softbody` (the default) dents, `durable`
and `arcade` do not, `damage_scale` makes them tougher or softer. The profile is saved with the game's scenes.

**Before a wall** too: a car that a script or an agent drives turns soft when something fixed stands where it will be
within a second (`near_time`), so it dents like the one you drive.

**In traffic** a car becomes a soft body only when it is in a crash or about to be, at most `crash_budget` (8) of them at
once, nearest first; the others near it are rigid, and it keeps its dents when it goes back to a cheaper level. What
has come off (`stray.rs`) stays on the road, and no longer counts for where the car's middle is or how big it is.

The console command `trafficloop [n] [kind]` puts n of them on a 40 m loop round the player. The traffic AI that drives
them over the road network (`traffic_start`, console `traffic`) is described in [TRAFFIC.md](TRAFFIC.md).

## Rust API for traffic

`src/vehicle/fleet.rs` is what a traffic AI uses:

```rust
use crate::vehicle::fleet::{self, CarKind, TrafficSpawn};
use crate::vehicle::levels::{Level, VehPath};

let id = fleet::spawn(e, &TrafficSpawn { kind: CarKind::Procedural("sedan".into()), x, z, yaw_deg,
    level: Some(Level::Light), path: Some(VehPath::new(points, limits_ms, false)), target_speed: 13.9, ..Default::default() })?;
fleet::set_path(e, id, Some(path), Some(speed))?;   // new route (None removes it)
fleet::set_target_speed(e, id, 8.0)?;
fleet::set_autopilot(e, id, false)?;                // drive a rigid or full car yourself with its controls
fleet::set_level(e, id, Some(Level::Rigid), true)?; // now, and pinned; None hands it back to the policy
let p = fleet::pose(e, id).unwrap();                // position, yaw_deg, forward, speed, level, progress, path_done
for ch in fleet::take_level_changes(e) { /* ch.id went from ch.from to ch.to because ch.reason */ }
```

`CarKind::Mod {model, config}` spawns a BeamNG car the same way. A path is a polyline in the site frame
(heights are taken from the ground) with a speed limit per point. Light and abstract cars follow it
kinematically; rigid and full cars with a path drive it themselves (pure-pursuit steering and a speed
controller on their pedals) unless the autopilot is off. Every car on a path slows for bends (3.5 m/s²
sideways), for the car ahead in its lane (2.5 m gap plus 1.4 s) and stops at the end of an open path.
`levels::decide` (the policy) and `levels::Fleet` (stepping) work on plain data and can be used without the
engine.

## Driving

The player gets in with V (or `vehicle_drive`); the camera follows behind and swings round in turns. Gamepads
drive with the walking bindings (left stick up for throttle, down to brake, sideways to steer; jump for the
handbrake); trigger pedals are not mapped yet. Actions `vehicle` (key V, d-pad up) and
`vehicle_reset` (key R) can be rebound like any other ([INPUT.md](INPUT.md)). An agent drives with
`vehicle_control {id, throttle, brake, steer, handbrake, clutch, gear}` (gear: a number, `R`, `N` or `auto`).

## Tools, console commands and events

| Tool | Does |
| --- | --- |
| `vehicle_list` | models and configurations on offer, vehicles spawned |
| `vehicle_mount {path}` | mount a mod zip, folder or BeamNG install |
| `vehicle_spawn {model?, config?, position?, yaw?, paint?, name?}` | build and spawn one (paint: hex, a name from the mod, or rgb) |
| `vehicle_info {id}` | nodes, beams, wheels, powertrain, parts, missing parts and what stood in |
| `vehicle_state {id}` | speed, gear, rpm, controls, wheels, orientation, damage |
| `vehicle_control {id, ...}` | pedals, steering, gear |
| `vehicle_drive {id? , exit?}` | put the player in or out |
| `vehicle_reset {id, here?}` | repair and stand upright |
| `vehicle_remove {id \| all}` | remove |
| `set_vehicle_physics`, `describe_vehicle_physics` | profiles |
| `vehicle_levels {auto?, full_budget?, rigid_budget?, full_radius?, ...}` | counts per level and why, CPU ms per level and per car, recent collisions; changes the level policy |
| `set_vehicle_level {id, level, pin?}` | put a car at full, rigid, light or abstract now (or `auto`) |
| `vehicle_path {id, points, speed_limits?, target_speed?, loop?, autopilot?}` | give a car a route to drive |

Tuning, lights, dashboard and seats have their own tools (`vehicle_tune`, `vehicle_tuning`, `save_tuning`,
`list_tunings`, `delete_tuning`, `tuning_options`, `vehicle_lights`, `vehicle_seats`): see
[Editing and tuning](#editing-and-tuning). `vehicle_spawn` takes `tuning` and `lights`; `vehicle_control` takes
the light switches and, for the aircraft profile, `pitch`, `roll` and `yaw`; `vehicle_state` adds `dashboard`,
`lights` and `animated_props`.


`vehicle_spawn` also takes `level` and `pin_level`; `vehicle_state` shows `level`, `level_reason` and path
progress.

Console: `cars`, `car [model] [config]`, `drive`, `exitcar`, `carreset`, `carphysics <profile>`, `carlevels`,
`carlevel <id> <level|auto>`, `trafficloop [n] [kind]`, `traffic ...` (the traffic AI, see [TRAFFIC.md](TRAFFIC.md)), `carlights`, `carleft`, `carright`, `carhazards`, `tune <name>`.

Events: `vehicle_spawned`, `vehicle_collision` (ids, impulse, closing speed, place), `vehicle_level` (id, from,
to, reason), `vehicle_damage` (energy absorbed, beams bent and broken, speed), `vehicle_part_broken`
(`broke:<group>`, `puncture:<wheel>`, `axle:<wheel>`).

## Editing and tuning

Every spawned vehicle can be edited while it runs, through the agent API (a visual editor will use the same
tools). The full guide is [VEHICLE_EDITOR.md](VEHICLE_EDITOR.md); in short:

- `vehicle_tune {id, ...}` changes engine (torque curve or scale, idle, redline, rev limiter, inertia), gearbox
  (ratios, final drive, shift points, auto or manual), suspension per axle (spring rate, bump and rebound damping,
  ride height, anti-roll, mapped onto the mod's `spring_*` / `shock_*` beams and torsion bars), tyre compound and
  pressure, brake torque, bias and ABS, aero (Cd, frontal area, downforce), ballast, damage-zone strength (front,
  rear, left, right, roof, underbody), paint (per slot colour, metallic, roughness, clear coat, presets), engine
  sound curves, boat and aircraft profiles, and jbeam variables. Everything applies live, except jbeam variables
  (the vehicle is assembled again in place) and paint (redrawn).
- `vehicle_tuning {id}` gives the tuning, the mod's values beside it and derived numbers: power and torque peaks,
  top speed per gear, 0-100 km/h estimate, weight distribution, centre of mass.
- Named tunings live in `tunings/` (`save_tuning`, `list_tunings`, `vehicle_spawn {tuning: name}`); scenes keep
  each vehicle's tuning.
- Lights work: headlights (L), indicators (, and .), hazards (/), brake and reverse lights; lamp meshes glow and
  headlights and brake lights cast real light (`vehicle_lights`, or the same fields in `vehicle_control`).
- The steering wheel (of the built-in cars too), rev counter and speedometer props move; `vehicle_state.dashboard` has the gauges and tells.
- `vehicle_seats {id}` gives every seat's hip, head, feet, steering wheel and pedals and every door's hinge and
  handle, with where to stand to get in, in the car frame and the world.
- Engines are voiced by the audio engine; the tuning's sound curves are stored but not yet used by it.

## Saving

Scenes and save games keep the physics profile with the level settings, mounted folders and every vehicle
(model, configuration, paint, place, tuning, light switches, a pinned level). Damage and paths are not saved yet: a loaded car is
whole, and a traffic AI gives its cars their routes again.

## Limits and what comes next

- Car-to-car collisions are node against triangle: two beams crossing edge to edge are not caught, and a node
  can slip through a gap in a mod's collision triangles. There is no self-collision within one car.
- Two cars resting pressed together cost about 2 ms a frame for their contacts (test profile); the contact
  grid is rebuilt every solver step.
- Rigid cars use a simple tyre model (slip stiffness and a friction circle, with the grip of the tyre and the surface). Their suspension is measured
  from the mod as spawned: a live tuning of springs or ride height reaches them only at the full level.
- `chemEnergy` (fire), `torsionHydros`, `triggers` and `events` of a mod are not simulated; `vehicle_info` lists them
  under `ignored_sections`. The modifier keys `$+`, `$*`, `$<+` and `$>+` are read as add, multiply, prepend and
  append, which BeamNG does not document.
- Every car keeps its full soft body in memory whatever its level (about 1 MB for an R34) and its own mesh on
  the GPU, so hundreds of BeamNG cars as distant traffic are heavy; use procedural cars for bulk traffic.
- A BeamNG car spawned straight at the rigid or light level keeps its unloaded spawn shape and settles a
  few centimetres the first time it goes full.
- Steering wheels, rev counters and speedometers move and lamps light up (see [VEHICLE_EDITOR.md](VEHICLE_EDITOR.md));
  boost, fuel, water and oil temperature gauges move too, pedals and gear levers do not yet.
- Meshes only in BeamNG's compiled `.cdae` format cannot be read (BeamNG itself writes these for its stock
  vehicles; mods ship `.dae`). `vehicle_info` lists meshes that could not be found.
- Engines are voiced by the audio engine (docs/AUDIO.md).
- The R34 (684 nodes, 4,111 beams) simulates about twelve times faster than real time on one slow server core
  (1.4 ms of a 16 ms frame); about ten full cars at once is the practical limit, the rest run at lighter levels.
- Gamepad triggers are not mapped to the pedals yet.

## Testing

The engine's tests include parsers and a small built-in car. Tests against a real mod are marked ignored:

    AUTBOT_TEST_MOD=/path/to/mod.zip cargo test --release vehicle -- --ignored --nocapture

`assemble_real_mod` builds and drives the first configuration, `load_real_meshes` reads its Collada files,
`build_real_visual` binds the meshes to the nodes, `crash_real_mod` drives it into a wall
(`AUTBOT_TEST_SPEED`, default 20 m/s), `editor_real_mod` reports the tuning's derived numbers, 0-100 km/h
stock and tuned, lamps, animated props and seats, `crash_two_real_cars` crashes two of them head on
(`AUTBOT_TEST_SPEED` each, default 13.9 m/s; `AUTBOT_TEST_OFFSET` sideways) and prints the cost of one car at
each level and the speed and height through level changes at speed.

`power_real_mod` prints power, torque and boost of every configuration; `sweep_real_mod` settles, launches, brakes,
corners and crashes each one (about 12 s of CPU per configuration) and fails if one explodes, leans or loses a wheel
on the way (`AUTBOT_TEST_CONFIG`, `AUTBOT_TEST_RIG=1`, `AUTBOT_TEST_TRACE=1`, `AUTBOT_TEST_NOABS=1`).

The level and collision tests (`cargo test vehicle::levels`) need no mod: procedural cars crash head on as
soft bodies (momentum, both dent, one event), a 162 km/h car hits a standing one (no tunnelling), soft
against rigid and rigid against rigid, a soft - rigid - soft round trip (shape within a millimetre, velocity
and energy kept, no spike after), a rigid car stands, drives, steers and brakes, a light car follows an
S-bend within 6 cm and stops at the end, light cars keep their distance, abstract timing, and the policy's
radii, hysteresis, budgets, dwell and forced levels.
