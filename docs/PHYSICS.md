# Physics: the simulation core

Autbot Engine simulates a small star system. Days, nights, seasons, moon phases and eclipses are not scripted:
they follow from where the bodies are. Gravity is not a constant: it follows from the bodies' masses. Things
have mass, weigh something, fall, float or sink. This page says what is simulated, how to use it, and where
the simulation stops.

## Contents

- [One clock](#one-clock)
- [Bodies: mass, radius, density, gravity](#bodies-mass-radius-density-gravity)
- [Orbits and days](#orbits-and-days)
- [The sky: sun, seasons, phases, eclipses](#the-sky-sun-seasons-phases-eclipses)
- [Gravity where you stand](#gravity-where-you-stand)
- [Air](#air)
- [Water: wading, swimming, diving](#water-wading-swimming-diving)
- [Matter: materials, mass, weight](#matter-materials-mass-weight)
- [Dynamic entities](#dynamic-entities)
- [Settings and presets](#settings-and-presets)
- [Tools, console commands and script functions](#tools-console-commands-and-script-functions)
- [State for rendering](#state-for-rendering)
- [What is not simulated](#what-is-not-simulated)

## One clock

There is one simulation clock: universe time in seconds. Every body's spin angle and its place in its orbit
are functions of it, and everything else (sun direction, day and night anywhere on any body, seasons, where
the moon is and how much of it is lit) follows from those positions.

The clock is read and set in days of the home planet:

| Value | Meaning |
| --- | --- |
| `day` (in `get_state`, scenes) | whole days of the home planet since the clock started |
| `time_of_day` (setting, 0 to 24) | the hour of the current day at the home planet's spawn site: 6 sunrise, 12 noon, 18 sunset |
| `clock.universe_time` (in `get_state`) | the same clock in seconds: `(day + time_of_day / 24) * day length` |

Setting `time_of_day` moves the clock within the current day. It no longer only "turns the sun": the moon and
the other planets move with it.

**The clock runs.** By default one real second is one simulated second, so a day on Terra takes 24 hours.

| Setting | Default | Effect |
| --- | --- | --- |
| `time_scale` | 1 | speed of the clock. 0 freezes the sky. 60 = sixty times faster. Negative runs backwards. |
| `day_length_minutes` | 0 | real minutes one day of the home planet takes at `time_scale` 1. 0 = real time. `20` gives 20-minute days. |

    autbot call set_settings '{"day_length_minutes": 20}'     # a day in 20 minutes
    autbot call set_settings '{"time_scale": 0}'              # freeze
    autbot call command '{"line":"time 18.5"}'                # jump to 18:30 today

`get_state` reports `clock.rate` (clock seconds per real second) and `clock.running`.

**Stills are deterministic.** `autbot shot` holds the clock at `--time` (or the scene's time) while it renders,
so the same command gives the same picture. `autbot bench` and the `step` and `play_test` tools advance the
clock by fixed steps. Scenes store `day` and `time_of_day`. A scene saved with `"time_scale": 0` stays frozen.

**Speeding up the clock speeds up the sky, not the mechanics.** With 20-minute days Terra's sky turns 72 times
faster, but a thrown stone, a swimmer and a ship in orbit still move in real seconds, and the forces of the
planet's spin (see below) are those of its real, slow rotation. Otherwise a 20-minute day would throw you off
the equator. At `time_scale` 1 with `day_length_minutes` 0 everything is consistent.

## Bodies: mass, radius, density, gravity

A body is a sphere with a radius and a mass. Everything else follows:

| Quantity | Formula |
| --- | --- |
| surface gravity | `g = G M / r^2` |
| mean density | `M / (4/3 pi r^3)` |
| escape velocity | `sqrt(2 G M / r)` |
| low orbit speed | `sqrt(G M / r)` |

`get_body` returns these under `physical`. `define_body` accepts **any two** of `radius`, `mass`, `density`,
`surface_gravity` and `escape_velocity` and derives the rest:

    autbot call define_body '{"name":"Pebble","parent":"Terra","radius":20000,"density":3000,
                              "orbit":{"period":36000},"preset":"moon","atmosphere":0}'
    autbot call get_body '{"body":"Pebble"}'      # physical.surface_gravity 0.0168 m/s^2, orbit.semi_major_axis derived

- More than two values are accepted if they agree to within 1%. If they do not, the call is refused and the
  message says which value follows from which: `the values contradict each other: radius and mass give
  surface_gravity = 1.6685e-1, but surface_gravity = 5.000000e0 was passed...`
- One value changes that value on an existing body: a new `radius` keeps the surface gravity, anything else
  keeps the radius.
- In scene files a body stores `radius`, `mass` and `surface_gravity`. Leave `mass` or `surface_gravity` at 0
  to have it derived (old scenes have `mass: 0`). A scene whose values contradict each other does not load,
  and the error says so.

The default system, as the engine computes it:

| Body | Radius | Mass | Mean density | Surface gravity | Escape velocity |
| --- | --- | --- | --- | --- | --- |
| Helion (star) | 70,000 km | 2.68e28 kg | 18,650 kg/m³ | 365 m/s² | 226 km/s |
| Terra | 320 km | 1.505e22 kg | 109,700 kg/m³ | 9.81 m/s² | 2,506 m/s |
| Selene | 60 km | 8.74e19 kg | 96,600 kg/m³ | 1.62 m/s² | 441 m/s |
| Rust | 192 km | 2.04e21 kg | 68,900 kg/m³ | 3.7 m/s² | 1,192 m/s |

The planets are small so that the horizon curves and orbit is a short flight, and they have familiar gravity.
A small planet with Earth's gravity has to be very dense (Terra is twenty times as dense as the Earth). That is
a consequence of the choice, not an error; pass `density` instead of `surface_gravity` if you want rock.

## Orbits and days

**Orbits are Kepler ellipses** around the parent body: `semi_major_axis`, `eccentricity`, `inclination`,
`ascending_node`, `arg_periapsis`, `mean_anomaly` (degrees, at clock time 0). The **period is never typed in**.
It follows from the parent's mass and the size of the orbit (Kepler's third law, `T = 2 pi sqrt(a^3 / (G M))`):

| Body | Orbits | Semi-major axis | Period |
| --- | --- | --- | --- |
| Terra | Helion | 15,000,000 km | 99.9 days (its year) |
| Selene | Terra | 4,800 km | 18.3 hours |
| Rust | Helion | 26,000,000 km | 228 days |

`define_body` accepts `orbit.period` instead of `orbit.semi_major_axis` and derives the size. Passing both is
refused unless they agree. Change the parent's mass and every orbit around it changes its period. A `period`
in an old scene file is ignored.

**A day is one turn of the body.** `rotation_period` is the time for one turn against the stars (sidereal),
`axial_tilt` the angle of the axis. The day from noon to noon is slightly longer, because the body also moves
around the star: `1 / day = 1 / rotation_period - 1 / year`. `get_body` reports it as `physical.day_length`,
and `define_body` accepts `day_length` instead of `rotation_period`.

| Body | Rotation period | Day (noon to noon) | Axial tilt |
| --- | --- | --- | --- |
| Terra | 23.76 h | 24.00 h | 20.8° |
| Selene | does not spin | none: a point on it sees the sun go round once per orbit of Terra | 0 |
| Rust | 25.0 h | 25.1 h | 25° |

Tests (`cargo test universe`) check that a body is back where it started after one period, that an eccentric
orbit keeps its energy and angular momentum over 200 laps, that the sun crosses the meridian at 12:00 on every
day of two years, and that it never jumps.

## The sky: sun, seasons, phases, eclipses

All of this is geometry on the positions at the current clock time.

- **Sun direction**: the direction from where you stand to the star, in the turning frame of your body.
- **Seasons**: Terra's axis is tilted 20.8°, so over its 100-day year the noon sun at the spawn site moves
  from 20.8° on one side of the zenith to 20.8° on the other, and days get longer and shorter away from the
  equator. The `season` setting (or `season_auto`, which follows the orbit) gives the look: the southern
  hemisphere half a year on, the tropics with a dry season instead of a winter, snow in cold country in winter
  (see SETTINGS.md). The weather does not change with the season.
- **Moon phases**: the lit fraction of a body's disc is `(1 + cos angle) / 2`, where the angle is measured at
  that body between the star and you. Selene goes from new to full and back in 18.45 hours.
- **Eclipses**: the fraction of the star's disc hidden behind another body, from disc sizes and separation.
  A solar eclipse is `sun.eclipse > 0` where you stand; a lunar eclipse is `in_shadow > 0` on the moon. With
  Selene's 18° inclined orbit they are rare, as they should be.

`get_sky` returns all of it for any place:

    autbot call get_sky '{"body":"Terra","lat":0,"lon":30}'
    # {clock: {day, time_of_day, year_fraction, ...},
    #  sun: {elevation_deg, azimuth_deg, up, eclipse, eclipsed_by, angular_diameter},
    #  bodies: [{name: "Selene", elevation_deg, azimuth_deg, angular_diameter, phase, in_shadow, up}, ...]}

`get_state` carries the short form: `sun.elevation_deg` and `sun.eclipse` at the player.

## Gravity where you stand

The player and everything else feel the pull of the bodies' masses at their distance:

- **Own body**: `G M / r^2` towards its centre, so gravity is weaker on a mountain and a quarter as strong one
  radius up. Below the datum radius it falls off linearly towards the centre (a uniform sphere).
- **The other bodies**: their pull at your position minus their pull on the body you are tracked against (the
  tide). On the ground this is a ten-thousandth of g. Between Terra and Selene it grows until the moon wins, so
  the handover from one body to the next has no jump: when you cross into another sphere of influence only the
  frame of reference changes, and your velocity is carried over as it is seen from outside.
- **Spin**: positions are kept in the turning frame of the body, so free fall includes the centrifugal and
  Coriolis terms. An orbit is integrated as seen from outside and put back into the turning frame every step.

`gravity_at` reports the total and each body's share anywhere:

    autbot call gravity_at '{"lat":0,"lon":0,"alt":320000}'
    # gravity 2.456 (a quarter of 9.81, one radius up), by_body: Terra 2.456, Helion 0.0079, Selene 0.0002, ...
    # plus tide, air_density, escape_velocity, circular_orbit_speed, circular_orbit_period

**Walking** uses gravity times `player_gravity_scale` (default 2, so the jump is firm; 1 is realistic).
**Orbit mode** (`orbit [altitude]`) is free fall under the real gravity; the tests fly ten laps and check the
Kepler period, the energy and the angular momentum. `gravity_scale` multiplies all gravity everywhere.

## Air

A body with `atmosphere` 1 has air of 1.225 kg/m³ at its datum radius, thinning by a factor e every 8 km and
ending at 60 km (where the sky turns to space). `atmosphere` scales the density; 0 is a vacuum.

With `air_drag` on (the default), drag is `1/2 rho Cd A v^2`:

- A falling walker reaches **terminal velocity**, about 52 m/s at sea level under 1 g (73 m/s with the default
  doubled walking gravity), instead of speeding up for ever.
- **Low orbits decay.** `orbit` without a number puts you at a quarter of the radius (80 km on Terra), above
  the air. `orbit 20000` is inside it: you slow down and come down. Fly higher, or `set air_drag false`.
- Dynamic entities are slowed according to their shape, size and mass: a wooden ball of 20 cm falls at
  52 m/s, a stone one much faster, and in a vacuum a foam sheet falls like a stone.

## Water: wading, swimming, diving

Water is no longer a floor. Where the ground is below the sea level of a body, there is water above it and
the player can be in it and under it.

| Depth of the feet | What happens |
| --- | --- |
| up to 1.25 m | **Wading.** You walk on the bed, slower the deeper you are (down to 45% of walking speed). Jumping works. |
| deeper | **Swimming.** You float with your eyes 27 cm above the water and tread water without input. Swimming speed is 1.8 m/s, 2.6 m/s with run (a fit swimmer): slower than walking. |
| (waves) | The surface you float at is the moving one: a swimmer rides the swell up and down and the surf lifts you near a beach (see "Waves" below). |
| at an edge | **Climbing out.** Swim against a ledge, a pontoon, a raft or a boat's side no more than 1.1 m above the water and you pull yourself up onto it. |
| under the surface | **Diving.** The movement keys work along the view direction. Letting go lets buoyancy bring you up slowly (about 0.4 m/s, slower the deeper you are). |

### Waves

The sea moves: four long-crested waves of 17 to 71 m run across it in different directions, each at the speed
deep water gives a wave of its length (a 71 m wave passes every 6.7 s). They grow with the `wind` setting, the
long ones fastest (crest to trough about 0.5 m at `wind` 1, 2 m at 2.5, 4 m in a gale), and need deep water: the
open sea has the long swell, shallow and sheltered water (lakes, bays, the shelf) only the short chop. On every
shore breakers run in along the lines of equal depth every 7.5 s, steepen and tip over in the last metre or two,
and send the swash up the beach and back. Rivers have no waves. The player, the camera (`camera.underwater`, the
picture under water) and floating bodies all use the same moving surface that is drawn (src/swell.rs and its twin
in shaders/water.wgsl). Within 250 m of the camera the water's mesh itself moves; further off (out to 1.5 km) the waves are in its
shading only. A flyer over the sea rides it too: a crest never rises over the camera (flying down still dives).

| Input | In water |
| --- | --- |
| `W A S D` | swim. At the surface: along the surface. Under water, or looking more than 20° down: where you look. |
| `Ctrl` or `C` (`crouch` in `set_input`) | dive, swim down |
| `Space` (`jump`) | swim up |
| `Shift` (`run`) | swim faster |

The body is 75 kg at 985 kg/m³, slightly lighter than water, so buoyancy (the weight of the displaced water)
almost cancels gravity under water; treading water does the rest at the surface. Swimming is a push against
the water's drag, so you gather way, glide on when you stop, and drift with a river's current (wading in a strong
one you are swept off your feet). Water drag stops a fall within a metre or two. The sea bed is solid: you can swim down to it and along it, not through it. Swimming
towards a beach you find the bed, wade and walk out. In fly mode the camera can go under water too (the
ground still stops it; noclip goes through everything).

State and events:

| Where | Field | Meaning |
| --- | --- | --- |
| `get_state` `player` | `in_water` | feet more than 0.5 m under the surface |
| | `swimming` | floating or swimming rather than standing |
| | `head_under_water` | the eye is below the surface |
| | `water_depth` | metres from the surface down to the feet |
| | `depth` | metres from the surface down to the eye (0 above water) |
| `get_state` `camera` | `underwater`, `water_depth` | the same for the camera in any mode; `water_depth` is negative above the surface, null over land |
| `poll_events` | `entered_water`, `left_water` | as before |
| | `submerged`, `surfaced` | the head goes under, comes back up |

There is no breath meter or drowning: build that in a script from `player_underwater()` if the game wants it.

## Matter: materials, mass, weight

Every entity has a mass. Unless told otherwise it is the density of its material times the volume of its shape:

| Field | Meaning |
| --- | --- |
| `material` | a name from the table below. Default: `stone`, or `wood` for trees. |
| `density` | kg/m³, instead of the material's |
| `mass` | kg, instead of density times volume. With `density` as well, the two say how much material there is: a hollow shape that still displaces its whole volume. |

Volumes at scale `[x, y, z]`: cube `x y z`, sphere `pi/6 x y z`, cylinder `pi/4 x y z`, cone `pi/12 x y z`,
plane a sheet 1 cm thick. Trees and imported models count as half of their box.

`list_materials` returns the table:

| Material | Density kg/m³ | Bounce | Friction | Floats in water |
| --- | --- | --- | --- | --- |
| helium | 0.166 | 0.3 | 0.3 | yes (and rises in air) |
| air | 1.225 | 0.3 | 0.3 | yes |
| foam | 40 | 0.4 | 0.7 | yes |
| cork | 240 | 0.5 | 0.6 | yes |
| snow | 300 | 0.05 | 0.3 | yes |
| wood | 650 | 0.4 | 0.5 | yes |
| ice | 917 | 0.2 | 0.05 | yes, nine tenths under |
| plastic | 950 | 0.5 | 0.4 | yes |
| flesh | 985 | 0.1 | 0.6 | just |
| water | 1,000 | 0 | 0.1 | |
| rubber | 1,100 | 0.8 | 0.9 | no |
| sand | 1,600 | 0.05 | 0.7 | no |
| concrete | 2,400 | 0.2 | 0.7 | no |
| glass | 2,500 | 0.6 | 0.4 | no |
| stone | 2,650 | 0.3 | 0.7 | no |
| aluminium | 2,700 | 0.4 | 0.5 | no |
| steel | 7,850 | 0.5 | 0.6 | no |
| iron | 7,870 | 0.3 | 0.6 | no |
| lead | 11,340 | 0.1 | 0.6 | no |
| gold | 19,300 | 0.2 | 0.5 | no |

**Weight** is mass times gravity where the thing is: `get_entity` returns `physics: {mass, volume, density,
gravity, weight, floats_in_water, ...}`. The same cube weighs 6,377 N on Terra and 1,053 N on Selene.

## Dynamic entities

Static entities (the default) are not simulated and cost nothing. `dynamic: true` makes an entity a rigid body:

    autbot call spawn_entity '{"mesh":"sphere","material":"rubber","dynamic":true,"scale":[0.3,0.3,0.3],"position":[10,60,4]}'
    autbot call spawn_entity '{"mesh":"cube","material":"wood","dynamic":true,"lat":0,"lon":-140.3,"height":30}'
    autbot call apply_impulse '{"id":7,"impulse":[500,0,0]}'
    autbot call update_entities '{"filter":{"tag":"crate"},"set":{"dynamic":true,"material":"wood"}}'

Dynamic entities are simulated with [rapier](https://rapier.rs) as real rigid bodies, one simulation per
celestial body in its site frame. Each step (1/60 s or shorter) every entity gets:

- **Gravity** of its body at its height, `G M / r^2` times `gravity_scale`.
- **Buoyancy**: the weight of the water and air it displaces. The hull is cut by the water's surface where it is
  and as it lies, and the push acts at the middle of what is under water, so it rights or overturns the thing: a log
  lies on its side, a tall thin box falls over, a raft heels under a load off its middle. Wood floats with 65% of its
  volume under water, ice with 92%, stone lies on the bed, a hollow iron ball floats, a helium balloon rises. The sea's surface moves
  with the swell and the surf (see "Waves" below), so floating things ride them, pitch on their slopes and do not go to sleep on them. Rivers carry things along at the speed
  their slope and depth give (Manning's formula). Hitting the water throws up a splash (event `entity_splash`).
- **Drag** from air and water, `1/2 rho Cd A v^2`, with the shape's drag coefficient and the area it shows to
  the flow. This gives terminal velocity in air and a slow sink in water. Under water it acts on each side of the
  hull with the speed of that side, and the water that moves along adds to the mass.
- **Contacts** with its real shape (box, ball, cylinder, cone, capsule, thin plane; an imported
  model collides as its `.collision` sidecar if it has one (`generate_collision`), else as a box; a `tree:` entity as its trunk) and rotation. Things **tumble**, roll, topple off edges, **stack** and **knock
  each other over**. They hit:
  - the **ground**, including terrain edits (built as small height tiles around whatever is moving);
  - **other dynamic entities**;
  - **static entities** with `collider: true` (walls, floors, ramps you build out of cubes);
  - **tree trunks** near them, on the body the player is on (felled trees stop being obstacles);
  - the **rocks, stumps, fallen trunks and logs** of the forest, in the shape they are drawn;
  - **vehicles**, both ways: a car shoves a crate and is slowed by what the crate gains, scatters cones, is stopped by
    a block and thrown aside by a boulder; a crate on a roof rides along;
  - **falling trees** and the trunks and logs they leave (a log under 600 kg comes loose when hit and rolls away);
  - **the player**, who pushes them out of the way by walking into them, with a person's strength: a crate slides,
    a car-sized block does not. You can stand on moving things and ride along.
  Bounce is the material's `restitution` (or the entity's own), sliding is `friction`.
- **Sleep**: something at rest is skipped until it is moved, pushed, hit or changed.

`upright: true` keeps a dynamic entity from tipping over: it falls, slides and is pushed but never rotates
(crates on a deck, characters). A hit harder than about 3 m/s raises the event `entity_hit` `{id, speed,
position}` and makes a thud whose pitch and loudness follow the speed.

`velocity` is a field like any other (m/s, site frame). `apply_impulse` adds momentum: the velocity changes by
impulse / mass. A dynamic entity with `snap_to_ground` is given its real height once and then moves freely.

Limits of the rigid bodies are listed under [What is not simulated](#what-is-not-simulated).

## Settings and presets

| Setting | Default | Range | Meaning |
| --- | --- | --- | --- |
| `time_scale` | 1 | -100,000 to 100,000 | speed of the clock; 0 freezes the sky |
| `day_length_minutes` | 0 | 0 to 100,000 | real minutes per day of the home planet; 0 = real time |
| `gravity_scale` | 1 | 0 to 100 | multiplies all gravity |
| `player_gravity_scale` | 2 | 0 to 100 | extra factor on gravity for the walking player |
| `air_drag` | true | | air slows things down (water always does) |

Two presets set them together, with `set_settings {"physics": "realistic"}` or the console command
`physics realistic`:

| Preset | `gravity_scale` | `player_gravity_scale` | `air_drag` | `time_scale` | `day_length_minutes` |
| --- | --- | --- | --- | --- | --- |
| `realistic` | 1 | 1 | on | 1 | 0 (real time) |
| `arcade` | 1 | 2 | off | 1 | 20 |

The defaults are in between: real-time days and drag like `realistic`, the firm jump of `arcade`, so walking
feels as it did before. They are world settings: they travel with scenes and are not kept in the user's file.

Per body, `define_body` sets `mass` / `surface_gravity`, `rotation_period` / `day_length`, `axial_tilt`,
`atmosphere` and the orbit. A low-gravity game is `define_body {"name":"Terra","surface_gravity":3}` or
`set_settings {"gravity_scale": 0.3}`.

## Tools, console commands and script functions

| Tool | What it does |
| --- | --- |
| `get_state` | adds `clock`, `sun`, `camera.underwater`, `body.gravity` (at the player), `body.air_density`, and the water fields of `player` |
| `get_sky {body?, lat?, lon?, alt?}` | sun, bodies, phases and eclipses from a place |
| `gravity_at {body?, lat/lon/alt or x/y/z}` | gravity and its parts, air density, escape and orbit speed at a point |
| `get_body`, `list_bodies` | `physical` block; mass, density, escape velocity, day length |
| `define_body` | any two of `radius`, `mass`, `density`, `surface_gravity`, `escape_velocity`; `rotation_period` or `day_length`; `axial_tilt`; `orbit.semi_major_axis` or `orbit.period`. Orbit fields you do not pass keep their values. A new planet or moon needs an orbit. |
| `spawn_entity`, `update_entity`, `update_entities` | `dynamic`, `material`, `density`, `mass`, `velocity`, `restitution`, `friction` |
| `get_entity` | `physics` block |
| `apply_impulse {id, impulse?, velocity?}` | push a dynamic entity |
| `list_materials` | the materials table |
| `set_input`, `play_test` steps | `crouch` (dive) next to `jump` (swim up) |
| `set_settings {"physics": "realistic" / "arcade"}` | physics presets |

Console: `time <hours>`, `timescale <x>`, `daylength <minutes>`, `physics realistic|arcade`, `orbit [altitude]`.

Script functions (see [SCRIPTING.md](SCRIPTING.md)):

    get_mass(id)  get_weight(id)  get_velocity(id)  set_velocity(id,x,y,z)  apply_impulse(id,x,y,z)
    set_dynamic(id,true)  set_material(id,"wood")  gravity_at(y)  air_density(y)
    time_of_day()  day()  sun_elevation()  player_in_water()  player_underwater()

A street lamp that follows the real sun, and a crate dropped every ten seconds:

    fn update(dt) { set_emissive(ID, if sun_elevation() < -2.0 { 6.0 } else { 0.0 }); }

    fn update(dt) {
        if time() % 10.0 < dt {
            let p = get_pos(ID);
            let c = spawn("cube", p[0], p[1] + 20.0, p[2]);
            set_material(c, "wood");
            set_dynamic(c, true);
        }
    }

## State for rendering

For whoever draws the water, the sky and the light:

| State | Where | Meaning |
| --- | --- | --- |
| camera under water | `Engine::camera_underwater()`, `Engine::camera_water_depth()` (metres, negative above the surface, `None` over land); in walk mode also `player.head_under_water` and `player.eye_depth` | switch to the under-water look, fog by depth |
| sun, moon, planets | unchanged: `build_frame` takes them from `cosmos.positions(utime())` | they now move with the clock |
| eclipse | `cosmos.sky(utime(), frame_body, eye).eclipse` (0 to 1) | not applied to the light yet: multiply the sun's intensity by `1 - eclipse` |
| lit fraction of a moon | `cosmos.sky(...).bodies[i].phase`, `.in_shadow` | for moonlight strength at night (today a constant) |

## What is not simulated

So that nothing here is mistaken for more than it is:

- **Bodies move on rails.** Each follows its Kepler ellipse around its parent's centre. They do not pull on
  each other's orbits, and a planet does not wobble around the common centre of mass with its moon. The player
  and entities feel all of them; the bodies themselves do not.
- **Time compression moves the sky only** (see [One clock](#one-clock)).
- **Rigid bodies feel only their own body's gravity** (no tide) and none of the spin terms. Imported models without a
  collision sidecar collide as boxes. Trees are obstacles only on the body the player is on.
  Positions are in the site frame, which is distorted far from the spawn site.
- **One sea level per body**, and rivers that run down to it. No lakes above it; the swell and
  the surf move the sea's surface, but things make no wakes. Water has no
  temperature and does not freeze.
- **No damage, breath or stamina.** Falls, drowning and cold are game rules; the events and state are there to
  build them (`landed`, `submerged`, `player_underwater()`, velocity).
- **The air** has the same scale height and top on every body, whatever its gravity, and there is no wind
  force on things.
- **Tidal locking is not automatic.** Selene does not spin; give a moon a `rotation_period` equal to its
  orbital period to lock it.
- **Seasons** change the sun's path only: no climate, snow line or vegetation response.
- **Eclipses** are computed but do not dim the light yet (see [State for rendering](#state-for-rendering)).
- The default walking gravity is doubled (`player_gravity_scale` 2). Set it to 1 for a realistic jump.
