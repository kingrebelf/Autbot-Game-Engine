# Vehicle editor: tuning, lights, dashboard, seats

Every vehicle spawned from a BeamNG mod (see [VEHICLES.md](VEHICLES.md)) can be edited while it runs: engine,
gearbox, suspension, tyres, brakes, aerodynamics, weight, how strong each part of the body is, paint, engine
sound, and simple boat and aircraft physics. Lights, indicators and the dashboard work, and every vehicle reports
where its seats, doors, steering wheel and pedals are, for characters getting in and out.

Everything is in the agent API now; the visual editor that comes later calls the same tools.

## Contents

- [Quick start](#quick-start)
- [How a tuning works](#how-a-tuning-works)
- [The sections](#the-sections)
- [Derived numbers](#derived-numbers)
- [Saving tunings](#saving-tunings)
- [Lights and indicators](#lights-and-indicators)
- [Dashboard and animated props](#dashboard-and-animated-props)
- [Seats and entry points](#seats-and-entry-points)
- [Engine sound](#engine-sound)
- [Boat and aircraft profiles](#boat-and-aircraft-profiles)
- [Tools and console commands](#tools-and-console-commands)
- [Limits](#limits)
- [Testing](#testing)

## Quick start

    autbot call vehicle_spawn '{"model": "r34kovl"}'
    autbot call vehicle_tuning '{"id": 1}'                       # what it has, and the derived numbers
    autbot call vehicle_tune '{"id": 1, "engine": {"torque_scale": 1.4}, "tyres": {"compound": "slick"}}'
    autbot call vehicle_tune '{"id": 1, "suspension": {"front": {"spring_rate": 110000, "ride_height": -0.02}}}'
    autbot call save_tuning '{"id": 1, "name": "track"}'         # tunings/track.json
    autbot call vehicle_spawn '{"model": "r34kovl", "tuning": "track"}'
    autbot call vehicle_lights '{"id": 1, "headlights": "low", "indicator": "left"}'
    autbot call vehicle_seats '{"id": 1}'

## How a tuning works

A tuning is a sparse JSON object: every field is optional and a missing field means "as the mod has it".
`vehicle_tuning` returns three versions side by side:

- `tuning`: what this vehicle changed (the overlay);
- `imported`: the same shape filled with the mod's own values (torque curve, gear ratios, spring rates...);
- `effective`: the imported values with the overlay laid over them, field by field.

`vehicle_tune` merges its fields into the vehicle's current tuning: objects key by key, lists replaced whole,
and `null` clears a field (back to the mod's value), so `{"aero": null}` undoes all aero changes. `replace: true`
starts from nothing; `load: "name"` starts from a saved tuning. Misspelled fields are refused, not ignored.

Everything applies to the running vehicle, without a respawn, except:

| field | what happens |
| --- | --- |
| `vars` (jbeam variables) | the vehicle is assembled again from its parts and put back where it is, same id (`rebuild: false` to wait) |
| `paint` | the drawn mesh is rebuilt (about as long as a spawn's `build_ms`); the simulation is untouched |

The solver's values at spawn are kept, so applying a tuning again (or a different one) never drifts: a spring
rate is always the spawn value times new / imported. Damage done so far is kept.

## The sections

Car frame, used by ballast and seats: metres from the vehicle's reference node, **x right, y up, z back**
(forward is -z). It is the frame the drawn mesh uses.

| section | fields | how it is applied |
| --- | --- | --- |
| `engine` | `torque_curve` `[[rpm, Nm]...]`, `torque_scale`, `boost_psi` (the wastegate of a turbocharged engine), `idle_rpm`, `redline_rpm`, `rev_limiter_rpm`, `inertia` (kg m²), `tcs` | the drivetrain's curve, idle governor, fuel cut, inertia; the automatic upshift follows the power peak unless `gearbox.shift_up_rpm` or `redline_rpm` is set |
| `gearbox` | `ratios` (forward, first first), `reverse`, `final_drive`, `shift_up_rpm`, `shift_down_rpm`, `mode` (`auto`/`manual`) | gear ratios; every differential is scaled by new / imported final drive (so a 4x4 stays matched); `manual` turns the automatic off for this vehicle |
| `suspension` | `front`, `rear`: `spring_rate` (N/m), `bump_damping`, `rebound_damping` (N s/m), `ride_height` (m, + up), `anti_roll` | see below |
| `tyres` | `compound` (`stock`, `street`, `sport` +8 %, `slick` +25 %, `offroad` -10 %, `snow` -18 % on tarmac), `grip` (multiplier), `pressure_front_psi`, `pressure_rear_psi` | friction of the tread nodes; air pressure of each tyre |
| `brakes` | `torque_nm` (all service brakes together), `bias_front` (0..1), `parking_torque_nm`, `abs` | shared over the wheels that had brakes; ABS for this vehicle only |
| `aero` | `drag_coefficient`, `frontal_area` (m²), `downforce_front`, `downforce_rear` (N at 100 km/h, with the square of speed), `body_aero_scale` | setting Cd or area replaces the mod's per-triangle drag with 0.5 ρ Cd A v² at the centre of mass (unless `body_aero_scale` is set too); downforce pushes on the nodes ahead of and behind the centre of mass |
| `ballast` | `[{mass_kg, position [x, y, z] car frame, name}]` | mass added to the six nearest body nodes |
| `damage` | `zones: {front, rear, left, right, roof, underbody: {deform, strength}}` | multipliers on the force it takes to dent and to break the zone's beams |
| `paint` | `preset`, `slots: [{color "#rrggbb", metallic, roughness, clearcoat}]` | three slots as in BeamNG; metallic paints (≥ 0.5) draw with the metal shader |
| `sound` | see [Engine sound](#engine-sound) | the engine voice |
| `water`, `aircraft` | see [Boat and aircraft profiles](#boat-and-aircraft-profiles) | extra forces |
| `vars` | `{"$spring_F": 90000, ...}` | jbeam variables; `vehicle_tuning` lists each with its range, unit, category and title |

**Suspension mapping.** The front axle is the frontmost group of wheels, the rear every axle behind it. Springs
are the beams BeamNG names `spring_*`, dampers `shock_*` or `damper_*`, anti-roll bars the torsion bars (and beams
named `arb`, `sway` or `stabil`); each belongs to the axle nearest it. A mod without those names gets its springs
guessed (precompressed beams of 5-600 kN/m by a wheel) and its dampers (beams that only damp);
`vehicle_tuning.found.suspension_found_by` says `named` or `guessed`. Ride height lengthens the springs (and moves
the dampers' stops) by the given metres; the body rises by about that much on a strut and less on a lever arm.
The precise alternative for mods that have them is the jbeam variables (`$springheight_F`, `$spring_R`...).

**Damage zones** come from where each beam's middle sits in the body's box: front and rear are the outer 20 % of
the length, roof the top 30 % of the height, underbody the bottom 15 % (and the middle strip), left and right the
rest. Tyre and hub beams belong to no zone. `vehicle_tuning.found.zone_beams` counts them.

## Derived numbers

`vehicle_tuning.derived` (and every `vehicle_tune` reply): mass, centre of mass (car frame and vehicle space),
weight distribution front/rear and left/right, wheelbase, torque and power peaks (with rpm), power to weight,
driven wheel radius, top speed per gear (rev-limited and drag-limited), top speed and a 0-100 km/h estimate. The
estimates are a straight-line sum of forces (engine through the gears capped by the grip on the driven wheels,
drag, rolling resistance), not a simulation: run the car for the real figure.

## Saving tunings

Tunings are kept as `tunings/<name>.json` beside the engine (like `saves/` and `scenes/`; `AUTBOT_TUNINGS`
moves the folder). Names are 1-64 letters, digits, `-` or `_`. `save_tuning {id, name}` saves a vehicle's
overlay, `save_tuning {name, tuning: {...}}` a given one; `list_tunings`, `delete_tuning`. A saved tuning is
only an overlay, so it fits any vehicle (fields a vehicle lacks are ignored, and a warning says so).

Scenes and save games keep each vehicle's tuning and light switches with it, and `vehicle_spawn {tuning}` takes
a name or an object.

## Lights and indicators

    vehicle_lights {id, headlights: "off"|"parking"|"low"|"high"|true|false, high_beam, indicator: "left"|"right"|"off", hazards, fog_lights, auto_cancel}

The same fields work in `vehicle_control`. Brake lights follow the brake as applied (in automatic reverse
the pedals swap, so they light when the car is really braking), reverse lights the gear. Indicators flash 85 times
a minute (inside the legal 60-120), start lit, and switch themselves off when the steering has turned past a
third of lock their way and come back (`auto_cancel: false` stops that). Keys in a vehicle: **L** headlights
(off, low, high), **,** and **.** indicators, **/** hazards (actions `vehicle_lights`, `vehicle_indicator_left`,
`vehicle_indicator_right`, `vehicle_hazards`; rebind with `set_bindings`).

What lights up:

- **Lamp meshes glow** by function. Each lamp material gets a function at build time: from the mod's `glowMap`
  (the electric with the biggest weight in its `simpleFunction`: `lowbeam`, `highbeam`, `brake`, `reverse`,
  `signal_L`...), else from its name (`*brake*`, `*reverse*`, `*signal_l*`...), else "generic" (lit with the
  headlights). The draw passes the lit functions as a bit mask (entity `params.w`) and the shader lights only those.
- **Real light** (src/lights.rs, shared 64-per-frame budget) from the mod's `SPOTLIGHT` / `POINTLIGHT` props with
  a light function, using their colour, range and cone; functions the props do not cover get stand-ins at the body's
  corners. Headlights have the beam of a real lamp (`headlamp` in `shaders/lighting.wgsl`: a sharp edge just under level,
  brightest below it, faint close by; peak about 30 low, 55 high in the engine's brightness, 50-80 m); brake 0.35 at 7 m,
  tail 0.05, reverse 1, indicators 0.4. A high beam replaces the low beam's light.

Light functions (bits): 0 generic, 1 running, 2 lowbeam, 3 highbeam, 4 tail, 5 brake, 6 reverse, 7 signal_L,
8 signal_R, 9 fog.

## Dashboard and animated props

`vehicle_state` has `dashboard`: `speed_kmh` (from the wheels the mod marks as speedometer wheels), `rpm`,
`redline_rpm`, `gear` (`R`, `N`, `1`...), `throttle`, `brake`, `clutch`, `steering_wheel_deg`, and `tells` (lit
warning lamps: `signal_L`, `signal_R`, `lowbeam`, `highbeam`, `parkingbrake`, `abs`, `tcs`, `tyre`,
`checkengine`). `fuel`, `water_temp_c` and `oil_temp_c` are null: there is no fuel or heat model yet. It also has
`lights` and `animated_props`.

The mod's props turn with these values as in BeamNG (angle = rotation × clamp(value × multiplier + offset, min,
max)): the steering wheel (`steering`, ±450° at full lock), rev counter (`rpm`), speedometer (`wheelspeed`, m/s).
The axis is found from the mesh itself (the normal of the wheel's rim or the gauge face, by its thinnest
direction), turned towards the driver, and the turn is clockwise as the driver sees it, so it does not depend
on how the modder oriented the mesh. A steering wheel turns about its centre, a needle about its mesh's origin.

## Seats and entry points

    vehicle_seats {id}

returns, in the car frame and in the world (site) frame:

- per seat: `role` (driver/passenger), `row`, `side`, `hip` (the H point, where the pelvis sits), `head`,
  `left_foot`, `right_foot`, and for the driver `steering_wheel` and `pedals` (`clutch`, `brake`, `throttle`);
- `door` (index into `doors`), `stand` (outside, on the ground, beside the door opening, facing the car) and
  `approach` (further out and behind the door, clear of its swing: walk here first, then to `stand`);
- per door: `side`, `hinge` (front edge), `handle`, `rear_edge`, `length`, `height`, `open_angle_deg` (65) and
  which way it swings;
- `driver_side`, `ground_y` (car frame height of the tyres' contact), `notes` (what fell back), and
  `car_frame` (its origin and axes in the world) and `world.forward`, `world.heading`.

Where it comes from, and the fallbacks that make it work on any vehicle:

| what | from the mod | fallback |
| --- | --- | --- |
| seats | node groups named `*seat*` (not belts), clustered one per seat | two per row from the wheelbase and track: hip at half the wheelbase behind the front axle, 0.21 × width off the centre, 0.36 × height up; a second row 0.82 m back on cars longer than 3.9 m with a 2.4 m wheelbase |
| driver side | the `steering` prop, else a `driver` interior camera | left-hand drive (and a note) |
| steering wheel | the `steering` prop's mesh centre | 0.5 m ahead of and 0.3 m above the driver's hip |
| pedals | `brake`, `throttle`, `clutch` prop meshes | 0.85 m ahead of the hip on the floor: clutch 0.17 m left, throttle 0.14 m right of the brake |
| doors | node groups named `*door*` (not glass, panels, handles, tailgates) per side | the body side beside the seat |
| handle | a mesh named `*handle*` on that side (not interior) | 0.1 m in from the door's back edge, 0.95 m above the ground |

Doors are taken as front-hinged. Positions are of the vehicle at rest carried by its current frame: a dented door
does not move them. For a character: walk to `approach`, then `stand`; reach for `handle`; open the door about its
hinge by `open_angle_deg`; sit so the pelvis is at `hip` facing forward (-z); put the hands on `steering_wheel`
and the feet on the pedals.

## Engine sound

Every car's engine is voiced by the audio engine (docs/AUDIO.md, `vehicle_sound`), from its rpm, throttle and
gear changes. The tuning's `sound` section describes the voice as curves (the imported one guesses the cylinder
count from the engine's data or part names, else 6); the audio engine does not read these curves yet:

| field | meaning |
| --- | --- |
| `cylinders` | firing frequency = rpm / 60 × cylinders / 2 (four-stroke) |
| `volume`, `pitch` | master loudness (0..2) and a pitch multiplier |
| `layers` | up to 4: `{name, order (multiple of the firing frequency), gain [[rpm, 0..1]...], load (how much is throttle), roughness (pure tone to buzz)}` |
| `exhaust`, `crackle`, `intake` | noise with load and rpm, pops on lift-off above 3500 rpm, whine with load |

`src/vehicle/sound.rs` renders these curves offline (tests); wiring them into the audio engine is a follow-up.

## Boat and aircraft profiles

Simple physics for vehicles that need them, as extra forces held for the frame's steps (`vehicle_state.forces`
reports them):

- `water: {buoyancy, hull_drag, lateral_drag, propeller_thrust, rudder}`: each submerged node is lifted by
  `buoyancy` × its weight (full at 0.5 m deep); hull drag along and across; throttle drives the propeller (brake
  reverses at half), steering turns with speed through the water. Defaults: `tuning_options.defaults.water`.
- `aircraft: {wing_area, lift_slope, cl0, cl_max, cd0, induced, thrust, pitch_authority, roll_authority, yaw_authority}`:
  lift from the angle of attack (stalls at `cl_max`), parasitic and induced drag, throttle thrust, and control
  moments from `vehicle_control {pitch, roll, yaw}` (steering adds some yaw) that grow with the square of speed
  (full at 50 m/s).

`null` removes a profile.

## Tools and console commands

| tool | does |
| --- | --- |
| `vehicle_tune {id, engine?, gearbox?, suspension?, tyres?, brakes?, aero?, ballast?, damage?, paint?, sound?, water?, aircraft?, vars?, description?, load?, replace?, rebuild?}` | change the tuning |
| `vehicle_tuning {id}` | overlay, effective, imported, derived, found, variables |
| `save_tuning {name, id? \| tuning?}`, `list_tunings`, `delete_tuning {name}` | named tunings |
| `tuning_options` | compounds, paint presets, zones, light functions, default profiles |
| `vehicle_lights {id, headlights?, high_beam?, indicator?, hazards?, fog_lights?, auto_cancel?}` | lights |
| `vehicle_seats {id}` | seats, doors, entry points |
| `vehicle_spawn {..., tuning?, lights?}` | spawn tuned |
| `vehicle_control {..., headlights?, high_beam?, indicator?, hazards?, fog_lights?, pitch?, roll?, yaw?}` | lights and flight controls while driving |

Console: `carlights`, `carleft`, `carright`, `carhazards`, `tune <name>`.

## Limits

- No fuel or engine temperature model: those gauges read null and their needles stay at rest.
- The steering wheel lock is taken as 450° for every car (the jbeam's `steeringWheelLock` is not read yet).
- Prop axes are found from the mesh; a needle whose mesh origin is not its pivot turns about the wrong point.
  Pedal, gear lever and other props (`clutch`, `throttle`, `hPattern`...) do not move yet.
- Lamp glow is the lamp's own colour times a constant; BeamNG's separate `on` materials (other textures for lit
  lamps) are not used.
- Vehicle lamps cast no shadows (they sit inside the car's glass and housing), and every vehicle's lit lamps share the 64 lights per frame with lamps and fires.
- Ride height is applied along the spring, not solved for the body height; check `vehicle_state` after.
- Tyre compounds only scale friction (no wear, heat or surface types beyond `ground_friction`).
- The audio engine's engine voices do not read the tuning's sound curves yet.
- Seats assume front-hinged doors; sliding and gull-wing doors, motorbikes and buses get the generic layout.

## Testing

Unit tests (no mod, no GPU) cover the JSON round trip and merging, damage zones, seats from groups and from
fallbacks, light logic (blink rate, self-cancelling, brake and reverse lights, glowMap functions), the engine
voice, saved tunings, and a tiny jbeam car (`src/vehicle/testcar.rs`) on which torque, gearing, suspension,
brakes, tyres, ballast and damage zones are applied to the solver, re-applied without drift and taken back off,
and which accelerates slower with less torque or taller gears:

    cargo test vehicle::

Against a real mod (derived numbers, 0-100 km/h stock and with 50 % more torque, lamps, animated props, seats):

    AUTBOT_TEST_MOD=/path/to/mod.zip cargo test --release editor_real_mod -- --ignored --nocapture
