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
| `*.dds`, `*.png` | textures (DDS decoded at up to 512 px) |
| `info*.json` | model and configuration names |

Parts that are not in the mod are looked for in the other mounted content (the `common` vehicle first), as
BeamNG does.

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
to dent and to break), `grip`, `abs`, `tcs`, `auto_gearbox`, `steering_assist`, `ground_friction` (asphalt about
1, dirt 0.7, ice 0.1), `aero` and `rate` (steps per second, 2000 like BeamNG). `describe_vehicle_physics` lists
them all. Console: `carphysics arcade`. The profile is saved with scenes, so a game's start scene carries its choice.

## How the simulation works

- **Nodes and beams.** Each beam is a spring and damper. Beyond its `beamDeform` force a beam yields: its rest
  length moves (a dent) and the yield force stays where it was (perfectly plastic), so crumpled metal stays
  crumpled instead of springing the car back. Past `beamStrength` it snaps; past `deformLimit` it tears.
  Breaking any beam of a `breakGroup` drops the whole group (a door, a bumper, a wheel), except beams marked
  `breakGroupType: 1` (a snapped halfshaft loses drive but keeps the wheel on).
- **Stability.** An explicit 2000 Hz solver blows up if a node is too light for its beams. The engine softens
  only the beams around such nodes, by the amount needed (BeamNG avoids this by tuning; mods tuned for it are
  rarely touched). Dampers never snap from speed alone; nodes are capped at 150 m/s.
- **Tyres** are rings of nodes held to the hub by beams, with pressure from the wheel's `pressurePSI`; the ground
  pushes on each node with BeamNG-style static and sliding friction (`frictionCoef`, `slidingFrictionCoef`,
  `noLoadCoef`, `loadSensitivitySlope`). A tyre bursts when a tyre beam snaps or its volume collapses.
- **Drivetrain:** engine torque curve and inertia, clutch, gearbox (manual or automatic), differentials (open,
  locked, LSD, viscous), transfer case, brakes with ABS and traction control. Torque reaches the wheel as forces
  on the hub nodes, reacted by the axle.
- **World:** the ground under each node (terrain, 1 m grid around the car), water (buoyancy and drag), air density
  and gravity from the planet, tree trunks (a hard hit fells the tree through the destruction system), and every
  entity with `collider: true` (as a box).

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

Tuning, lights, dashboard and seats have their own tools (`vehicle_tune`, `vehicle_tuning`, `save_tuning`,
`list_tunings`, `delete_tuning`, `tuning_options`, `vehicle_lights`, `vehicle_seats`): see
[Editing and tuning](#editing-and-tuning). `vehicle_spawn` takes `tuning` and `lights`; `vehicle_control` takes
the light switches and, for the aircraft profile, `pitch`, `roll` and `yaw`; `vehicle_state` adds `dashboard`,
`lights` and `animated_props`.

Console: `cars`, `car [model] [config]`, `drive`, `exitcar`, `carreset`, `carphysics <profile>`, `carlights`,
`carleft`, `carright`, `carhazards`, `tune <name>`.

Events: `vehicle_spawned`, `vehicle_damage` (energy absorbed, beams bent and broken, speed), `vehicle_part_broken`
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
- The steering wheel, rev counter and speedometer props move; `vehicle_state.dashboard` has the gauges and tells.
- `vehicle_seats {id}` gives every seat's hip, head, feet, steering wheel and pedals and every door's hinge and
  handle, with where to stand to get in, in the car frame and the world.
- The driven car has a procedural engine voice from the tuning's sound curves.

## Saving

Scenes and save games keep the physics profile, mounted folders and every vehicle (model, configuration, paint,
place, tuning, light switches). Damage is not saved yet: a loaded car is whole.

## Limits and what comes next

- Vehicles do not collide with each other yet.
- Steering wheels, rev counters and speedometers move and lamps light up (see [VEHICLE_EDITOR.md](VEHICLE_EDITOR.md));
  pedals, gear levers, fuel and temperature gauges do not move yet.
- Meshes only in BeamNG's compiled `.cdae` format cannot be read (BeamNG itself writes these for its stock
  vehicles; mods ship `.dae`). `vehicle_info` lists meshes that could not be found.
- The driven car's engine has a procedural voice; tyres, crashes and other cars are silent.
- The R34 (684 nodes, 4,111 beams) simulates about six times faster than real time on one desktop CPU core, so
  a car costs roughly 3 ms per 16 ms frame; a handful at once is the practical limit for now.
- Gamepad triggers are not mapped to the pedals yet.

## Testing

The engine's tests include parsers and a small built-in car. Tests against a real mod are marked ignored:

    AUTBOT_TEST_MOD=/path/to/mod.zip cargo test --release vehicle -- --ignored --nocapture

`assemble_real_mod` builds and drives the first configuration, `load_real_meshes` reads its Collada files,
`build_real_visual` binds the meshes to the nodes, `crash_real_mod` drives it into a wall
(`AUTBOT_TEST_SPEED`, default 20 m/s), `editor_real_mod` reports the tuning's derived numbers, 0-100 km/h
stock and tuned, lamps, animated props and seats.
