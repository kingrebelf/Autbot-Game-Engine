# The universe model

The world of Autbot Engine is a star system of spherical bodies that you can walk on, fly around and orbit.
This page explains how it is organised, how positions are measured, how gravity works and which tools change it.

![The home planet Terra with its moon](images/globe.jpg)

## Contents

- [Structure](#structure)
- [The default star system](#the-default-star-system)
- [Coordinates](#coordinates)
- [Why f64, and the floating origin](#why-f64-and-the-floating-origin)
- [Gravity, movement and orbits](#gravity-movement-and-orbits)
- [Time of day](#time-of-day)
- [Tools](#tools)
- [In scene files](#in-scene-files)
- [Limits](#limits)

## Structure

    Universe
      Galaxy
        StarSystem                 one is active
          Body (star)              Helion
            Body (planet)          Terra
              Body (moon)          Selene
            Body (planet)          Rust

A body has a name, a kind (`star`, `planet` or `moon`), a parent it orbits, a radius, a surface gravity, an
orbit, a rotation, an atmosphere strength from 0 to 1, a terrain recipe and biome rules (see
[PROCGEN.md](PROCGEN.md)), a seed and a spawn site. The code is in `src/universe.rs`.

Planets and moons have terrain you can stand on. The star is a light source and a disc in the sky.

## The default star system

| Body | Kind | Radius | Surface gravity | Terrain preset | Atmosphere | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| Helion | star | 70,000 km | | | | the sun |
| Terra | planet | 320 km | 9.81 m/s² | `earthlike` | 1.0 | home; forests, seas at 40 m, 24-hour day, axis tilted 20.8° |
| Selene | moon of Terra | 60 km | 1.62 m/s² | `moon` | 0 | orbits 4,800 km from Terra's centre, once every 18.3 hours |
| Rust | planet | 192 km | 3.7 m/s² | `desert` | 0.25 | no vegetation |

The bodies are much smaller than real planets, so that a flight to orbit takes seconds and the curve of the
horizon is visible from a mountain. Terra's terrain ranges from about -800 m (sea floor) to about 1,720 m.

`list_bodies` (or the console command `bodies`) prints this table for the running engine, with each body's
current position and distance. `get_body {"body": "Terra"}` returns everything about one body.

The radius of the home planet is also a setting: `set planet_radius 600000` rebuilds the universe with a 600 km
Terra (range 2 km to 100,000 km). The moon and the other planet keep their sizes.

## Coordinates

There are two ways to say where something is. Every tool that takes a position accepts both.

### Latitude, longitude, altitude

`body`, `lat`, `lon` in degrees and `alt` in metres above the ground. This works anywhere on any body:

    autbot call screenshot '{"body":"Selene","lat":-17.8,"lon":-59.6,"alt":20000,"pitch":-30,"path":"moon.png"}'
    autbot call query_terrain '{"body":"Terra","latlon":[[0,0],[45,90]]}'

In the console: `tp ll 45 10 1000` (latitude, longitude, altitude) and `goto Selene 10 20 500`.

### The site frame

Every body has a **spawn site**, a point on its surface given as `[lat, lon]`. Terra's is at latitude 6.86,
longitude 153.02. Local positions are measured from it:

- `x` is metres east of the site, measured along the surface
- `z` is metres south of the site, measured along the surface
- `y` is metres above the body's datum radius (the "sea level zero" sphere; Terra's sea is at `y = 40`)

Near the site this is an ordinary flat world with +Y up, which is what entities, terrain edits, scripts and the
console command `tp x z` use. Far from the site the frame follows the curve of the planet: `(100000, 0, 0)` is
100 km east along the surface, not 100 km out into space. The mapping is an azimuthal equidistant projection, so
distances from the site and compass directions at the site are exact; shapes become distorted towards the far
side of the planet, where latitude and longitude are the better choice.

Yaw 0 looks north (-Z), yaw 90 east (+X). Pitch is positive upwards.

`get_state` returns both forms: `position` (site frame), `body`, `lat`, `lon` and `altitude`.

## Why f64, and the floating origin

A 32-bit float has about 7 significant digits. On a 320 km planet that leaves centimetres at best, and between
planets (Terra orbits 15 million km from its star) it leaves kilometres. So:

- **The simulation uses f64.** Every body has a body-fixed frame in 64-bit floats, and the player's position is
  stored in the frame of the body whose gravity dominates (its sphere of influence). Crossing into another
  body's sphere of influence converts the position and velocity into that body's frame.
- **The GPU gets small numbers.** Each frame the engine builds a *render frame*: a tangent frame at the camera,
  with the camera at the origin. Everything sent to the GPU is relative to it, in f32. This is the floating
  origin: the world moves around the camera, so precision is always best where you are looking.
- **Procedural noise stays exact.** Terrain and vegetation are generated on the GPU from positions on the
  sphere. Those are passed as fixed-point values (whole metres as integers plus an f32 fraction), so the noise
  is the same to the millimetre on the far side of the planet as at the spawn site, and the CPU copy of the
  generator (`src/procgen.rs`) agrees with the GPU copy (`shaders/planet.wgsl`).

## Gravity, movement and orbits

Gravity comes from the masses of the bodies: mostly the one you are on, pulling towards its centre with
`G M / r^2`, plus the small difference the others make (the tide). Mass, radius, density, surface gravity and
escape velocity of a body are one consistent set, orbits follow Kepler's laws, and a day is one turn of the
body. All of that, with the formulas, the numbers and the tests, is in [PHYSICS.md](PHYSICS.md).

| Mode | How to enter | Behaviour |
| --- | --- | --- |
| walk | default; `walk` | Walk 4 m/s, run 9 m/s, jump 6 m/s. Walking uses twice the body's gravity so jumps feel firm (`player_gravity_scale`). You collide with terrain, tree trunks, rocks and entities. In water you wade, swim and dive ([PHYSICS.md](PHYSICS.md#water-wading-swimming-diving)). |
| fly | `F`; `fly` | Free movement, no gravity. Base speed 40 m/s (mouse wheel or `speed N` changes it), 6x with `Shift`, and multiplied by height / 1,500 m once you are higher than that, so the trip to orbit is short. |
| noclip | `N`; `noclip` | Like fly, without collision. |
| orbit | `orbit [altitude]` | Free fall. You are given the speed for a circular orbit and keep circling. The movement keys are thrusters. Touching the ground returns you to walking. Inside an atmosphere (below 60 km) air drag slows you and the orbit decays. |

Measured on Terra, flying straight up with `Shift` held: 60 km after 30 seconds, 300 km after 40, 1,400 km after
50 and 6,900 km after 60.

`orbit` without a number uses a quarter of the body's radius as altitude:

| Body | Command | Altitude | Speed | One lap |
| --- | --- | --- | --- | --- |
| Terra | `orbit` | 80 km | 1,585 m/s | 26.4 min |
| Terra | `orbit 20000` | 20 km | 1,719 m/s | 20.7 min (in a vacuum; in Terra's air it decays) |
| Selene | `orbit` | 15 km | 279 m/s | 28.2 min |

The sphere of influence decides which body you belong to. Selene's reaches 612 km from its centre; inside it
the moon's gravity acts on you and positions are in Selene's frames.

`goto <body> [lat lon [alt]]` moves you to a body's spawn site (or the given place). `respawn` returns you to
the start position.

## Time of day

There is one simulation clock, and every body's spin and place in its orbit follow from it.
`time_of_day` (0 to 24 hours) is the solar time at Terra's spawn site: about 6 is sunrise there, 12 noon, 18
sunset. Changing it moves the clock within the current day: the planet turns under the sun, and the moon and
the other planets move too. Other longitudes have their own local time, and other bodies have their own day
and night depending on where they are and how they rotate.

The clock runs in real time by default (`time_scale` 1). `time_scale` 0 freezes the sky, and
`day_length_minutes` makes a day take that many real minutes. Terra's day is exactly 24 hours from noon to noon;
its rotation period against the stars is 23.76 hours, because it also moves around Helion once in 99.9 days.
Seasons, moon phases and eclipses follow from the positions: see [PHYSICS.md](PHYSICS.md#the-sky-sun-seasons-phases-eclipses)
and the `get_sky` tool.

## Tools

| Tool | What it does |
| --- | --- |
| `list_bodies` | every body with kind, parent, radius, mass, density, gravity, escape velocity, day length, orbit and current position |
| `get_body {body}` | one body in full, including its derived `physical` properties, the terrain recipe and biome in effect |
| `gravity_at {body?, lat, lon, alt}` | gravity at a point and each body's share of it, air density, escape and orbit speed |
| `get_sky {body?, lat?, lon?}` | where the sun and the other bodies are in the sky of a place, with phases and eclipses |
| `define_body {name, ...}` | add a planet or moon, or change fields of an existing one |
| `remove_body {name}` | remove a body (not the home planet, and not one that others orbit) |
| `set_terrain {body, preset / terrain / biome / seed / biomes}` | change how a body's terrain is generated, or make a new planet from a seed and a biome mix |

Adding a small moon to Terra and looking at it:

    autbot call define_body '{"name":"Pebble","kind":"moon","parent":"Terra","radius":20000,"surface_gravity":0.8,"orbit":{"semi_major_axis":2500000},"preset":"moon","atmosphere":0,"seed":5}'
    autbot call command '{"line":"goto Pebble"}'
    autbot call screenshot '{"body":"Pebble","lat":0,"lon":0,"alt":60000,"pitch":-89,"path":"pebble.png"}'
    autbot call remove_body '{"name":"Pebble"}'

`define_body` parameters: `name` (required), `kind`, `parent` (default: the star), any two of `radius` (1 km to
100,000 km), `mass`, `density`, `surface_gravity` and `escape_velocity` (the rest is derived; values that
contradict each other are refused), `rotation_period` or `day_length`, `axial_tilt`, `orbit` (`semi_major_axis`
in metres or `period` in seconds, one derived from the other and the parent's mass; `eccentricity`,
`inclination` and `mean_anomaly` in degrees; `get_body` shows every field), `preset`, `terrain`, `biome`,
`atmosphere` (0 to 1), `seed` and `spawn` (`[lat, lon]`). Calling it with the name of an existing body changes
only the fields you pass, also inside `orbit`. A new planet or moon needs an orbit.

Changing the universe rebuilds terrain and vegetation; the player stays in place when possible. A full worked
example, a new ocean planet with a moon, is in [PROCGEN.md](PROCGEN.md#worked-example-the-planet-aqua).

## In scene files

A scene stores the whole star system under `universe`, so custom planets travel with the scene. Three cases:

| `universe` in the scene | Meaning |
| --- | --- |
| a full description (what `save_scene` writes) | that star system |
| `{}` | the default star system |
| missing | an old flat-world scene: the default system is used and all heights are re-based onto Terra at the spawn site |

Entities carry an optional `body`, and the `player` block has `body`, `position`, `yaw`, `pitch` and `mode`.
See [SCENES.md](SCENES.md).

## Limits

- One star system is active. The Universe and Galaxy levels exist in the data model but there is no travel
  between systems.
- Bodies follow fixed Kepler orbits; they do not pull on each other's paths. The player and entities feel all
  of them. More limits of the simulation are in [PHYSICS.md](PHYSICS.md#what-is-not-simulated).
- Entities and terrain edits belong to one body and are positioned in its site frame.
- `remove_body` does not delete the entities that were placed on the removed body. Delete them first
  (`delete_entities`).
- With very large tree distances (the `ultra` and `extreme` presets), moving to a smaller body can stop the
  engine. See [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
- Flying to another body by hand works, but there is no landing aid: slow down with the mouse wheel as you
  approach.
