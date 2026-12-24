# Scripting

Gameplay is written in [Rhai](https://rhai.rs/book/), a small scripting language with a syntax close to
JavaScript and Rust. Scripts are plain text. They are stored inside scene files, so an agent can write, attach and
change behaviour without rebuilding the engine.

## Three ways to run script code

| Kind | How to create it | When it runs |
| --- | --- | --- |
| **Entity script** | The `script` field of an entity (`spawn_entity`, `update_entity`, or the scene file). | `init()` once, then `update(dt)` every frame, with `ID` set to the entity's id. Removed with the entity. |
| **Global script** | `set_script {name, source}`, or the `scripts` list of a scene file. | `init()` once, then `update(dt)` every frame, with `ID` = -1. |
| **One-off code** | `run_script {source}`, or the console command `script <code>`. | Immediately, once. The value of the last expression is returned. `ID` = -1. |

A script defines either or both of these functions:

```rust
fn init() {
    // runs once: when the script is first seen, after it is replaced through the API
    // (update_entity with a script, set_script), and after a scene's entities are loaded
}

fn update(dt) {
    // runs every frame; dt is the frame time in seconds (a float, at most 0.1)
}
```

Each frame the engine runs all entity scripts in the order the entities were created, then all global scripts
in the order they were installed. Console commands queued with `cmd()` run after all scripts.

## A first script

Spawn a cube that floats above the ground and spins:

    autbot.exe call spawn_entity "{\"mesh\":\"cube\",\"script\":\"fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], terrain_height(p[0], p[2]) + 1.5 + sin(time() * 2.0) * 0.3, p[2]); let r = get_rot(ID); set_rot(ID, r[0] + dt * 90.0, 0.0, 0.0); }\"}"

The same script, laid out:

```rust
fn update(dt) {
    let p = get_pos(ID);
    let ground = terrain_height(p[0], p[2]);
    set_pos(ID, p[0], ground + 1.5 + sin(time() * 2.0) * 0.3, p[2]);
    let r = get_rot(ID);
    set_rot(ID, r[0] + dt * 90.0, 0.0, 0.0);
}
```

This entity must not use `snap_to_ground`, because the script writes an absolute height.
With `snap_to_ground: true`, `position[1]` is a height above the ground and the script would simply write
`2.0 + sin(time() * 1.7) * 0.25` there, as the lantern in `scenes/vertical_slice.json` does.

## API reference

**Types matter.** Ids are integers. Every coordinate, angle, colour and scale argument must be a float:
write `3.0`, not `3`. Calling `set_pos(ID, 3, 0, 4)` fails with `Function not found: set_pos (i64, i64, i64, i64)`.
Convert with `to_float()` when needed: `ID.to_float()`.

### Entities

| Function | Returns | Description |
| --- | --- | --- |
| `get_pos(id)` | `[x, y, z]` | Stored position. Empty array if the entity does not exist. For a `snap_to_ground` entity, `y` is the height above ground. |
| `set_pos(id, x, y, z)` | | Set the position. |
| `move_by(id, dx, dy, dz)` | | Add to the position. |
| `get_rot(id)` | `[yaw, pitch, roll]` | Rotation in degrees. |
| `set_rot(id, yaw, pitch, roll)` | | Set the rotation in degrees. |
| `get_scale(id)` | `[x, y, z]` | Scale. |
| `set_scale(id, x, y, z)` | | Set the scale. |
| `set_color(id, r, g, b)` | | Set the colour, each 0 to 1. |
| `set_emissive(id, strength)` | | Set how strongly the entity glows. |
| `spawn(mesh, x, y, z)` | id | Create an entity at a position and return its id. `spawn_entity` is the same function. |
| `exists(id)` | bool | Whether the entity exists. |
| `despawn(id)` | | Delete the entity. A script may despawn its own entity. |
| `find(name)` | id or -1 | The first entity with that exact name. |
| `tagged(tag)` | array of ids | All entities that have the tag. |
| `has_tag(id, tag)` | bool | Whether the entity has the tag. |
| `add_tag(id, tag)` | | Add a tag. |
| `get_data(id, key)` | value or `()` | Read one key of the entity's `data` object. Missing keys give `()` (Rhai's "nothing"). |
| `set_data(id, key, value)` | | Write one key. Numbers, booleans, strings and arrays are stored; other values are stored as null. If `data` was not an object it becomes one. |

There is no function to read an entity's colour or name, or to change its `mesh` or `collider`. Use the agent
API for those.

### World and player

All positions are in the site frame of the body the player is on (metres east, up, south; see
[UNIVERSE.md](UNIVERSE.md#the-site-frame)).

| Function | Returns | Description |
| --- | --- | --- |
| `player_pos()` | `[x, y, z]` | Position of the player's feet. |
| `distance_to_player(id)` | float | Distance from the entity's stored position to the player's feet; -1.0 if the entity does not exist. Not meaningful for `snap_to_ground` entities, whose stored `y` is a height above ground. |
| `terrain_height(x, z)` | float | Ground height at a point, including terrain edits. |
| `slope_deg(x, z)` | float | Steepness of the ground in degrees. |
| `forest_density(x, z)` | float | 0 (open) to 1 (dense forest). |
| `biome(x, z)` | string | `water`, `meadow`, `broadleaf forest`, `conifer forest`, `alpine`, `rock` or `barren`. |
| `is_water(x, z)` | bool | Whether the point is under water. |
| `noise(x, z, wavelength, octaves, seed)` | float | World-anchored fractal noise, -1 to 1: the same value at the same place every time. `octaves` and `seed` are integers. |
| `scatter(mesh, count, x, z, radius, seed)` | array of ids | Place up to `count` copies of a mesh at random dry points in a circle and return their ids. `count` and `seed` are integers. For rules (slope, spacing, forest) use the `scatter` tool. |
| `time()` | float | Seconds of simulated time since the engine started. This is not the time of day. |
| `time_of_day()` | float | Hour of the day at the home planet's spawn site, 0 to 24. |
| `day()` | float | Whole days of the home planet since the clock started. |
| `sun_elevation()` | float | Height of the sun above the horizon where the player is, in degrees. Negative at night. |
| `gravity_at(y)` | float | Gravity in m/s² at height `y` on the player's body (from its mass and the distance to its centre, times `gravity_scale`). |
| `air_density(y)` | float | Air density in kg/m³ at height `y`; 0 in a vacuum. |
| `player_in_water()` | bool | The player is wading deeper than half a metre, or swimming. |
| `player_underwater()` | bool | The player's eye is below the water surface. |
| `rand()` | float | Pseudo-random number in [0, 1). The sequence is the same on every run. |

### Mass and motion

Every entity has a mass. Only entities made dynamic are moved by the physics step (gravity, drag, buoyancy,
ground contact); see [PHYSICS.md](PHYSICS.md#dynamic-entities).

| Function | Returns | Description |
| --- | --- | --- |
| `get_mass(id)` | float | Mass in kg: material density times volume, unless the entity has its own `mass`. |
| `get_weight(id)` | float | Mass times gravity where the entity is, in newtons. |
| `get_velocity(id)` | `[x, y, z]` | Velocity in m/s (zero for static entities). |
| `set_velocity(id, x, y, z)` | | Set the velocity and wake the entity. |
| `apply_impulse(id, x, y, z)` | | Add momentum in kg m/s: the velocity changes by impulse / mass. |
| `set_dynamic(id, bool)` | | Turn the physics step on or off for the entity. |
| `set_material(id, name)` | | Set the material (`wood`, `stone`, `iron`, ... see the `list_materials` tool). Unknown names are an error. |

### Lights

| Function | Description |
| --- | --- |
| `light_on(id, on)` | Switch an entity's light on or off (on gives it a lamp if it has none). |
| `set_light(id, brightness, range)` | 1 = the noon sun at 1 m; range in metres. |
| `set_light_color(id, r, g, b)` | 0..1 each. |

See [LIGHTS.md](LIGHTS.md).

### Particles

| Function | Description |
| --- | --- |
| `particles(preset, x, y, z)` | Start a particle effect at a place (presets in [PARTICLES.md](PARTICLES.md)). |
| `particles_on(preset, id)` | A particle effect that follows an entity. |
| `stop_particles(emitter_id)` | Stop an emitter; its particles fade out. |

### Animation

| Function | Description |
| --- | --- |
| `play_anim(id, clip)` | Loop a clip of the entity's glTF model; blends from the one before. |
| `play_anim_once(id, clip)` | Play a clip once and hold its last pose (event `animation_finished`). |
| `stop_anim(id)` | Back to the rest pose. |
| `set_anim_speed(id, speed)` | 1 as authored, negative plays backwards. |
| `get_anim(id)` | The clip playing, or `""`. |
| `set_anim_param(id, name, value)` | Set a parameter of the entity's animation graph (a number or `true`/`false`). |
| `anim_trigger(id, name)` | Fire a trigger parameter; the transition it fires uses it up. |
| `get_anim_param(id, name)` | The parameter's value, or `()` when it was never set. |
| `anim_state(id)` | The graph's current state, `"air/fall"` in a nested machine, or `""`. |
| `anim_events(id)` | Names of the animation events of the last frame, for example `["foot_l"]`. |
| `anim_root_motion(id)` | `[dx, dy, dz, yaw_deg]`: the graph's root motion of the last frame, in the site frame. |

See [ANIMATION.md](ANIMATION.md) and [ANIMATION_GRAPHS.md](ANIMATION_GRAPHS.md).

### Game UI

| Function | Description |
| --- | --- |
| `ui_text(id, text)` | Show or change a line of text on screen. |
| `ui_bar(id, label, value, max)` | Show or change a bar such as health or stamina. |
| `ui_remove(id)` | Take a widget off the screen. |
| `ui_toast(text, seconds)` | A short message near the bottom of the screen that goes away by itself. |
| `ui_notify(title, text, icon)` | A notice in the feed at the left edge, with a picture such as `"bag"` or `"star"` (`""` for none). |
| `rumble(strength, seconds)` | Shake the player's gamepad, strength 0 to 1. |

Place and style widgets with the `ui_show` tool; see [GAME_UI.md](GAME_UI.md).

### Engine

| Function | Description |
| --- | --- |
| `log(text)` | Print a line to the console, prefixed with `[script]`. Read it with `console_log`. |
| `print(value)` | The same, for any value. |
| `emit(name, data)` | Raise an event that agents receive through `poll_events`. Pass a string or a number as `data`; an object map arrives as `null` in this build. |
| `cmd(line)` | Queue a console command (see [PLAYING.md](PLAYING.md#command-reference)). It runs after this frame's scripts, and its output is printed to the console. |

`ID` is a constant: the id of the entity the script belongs to, or -1 in global and one-off scripts.

### What Rhai itself provides

The standard Rhai library is available: arithmetic, `sin`, `cos`, `tan`, `sqrt`, `abs`, `floor`, `round`, `min`,
`max`, `PI()`, strings with interpolation (`` `time ${hour}` ``), arrays (`push`, `len`, `for x in list`), object
maps, `if`/`else`, `while`, `loop`, `for`, and your own functions. See the [Rhai book](https://rhai.rs/book/).

## Rules and limits

- **No state between calls except entity data.** Each call starts with a fresh scope. Functions cannot see
  variables declared outside them. To remember something, store it with `set_data(ID, "key", value)` and read it back
  with `get_data`. A global script has no entity of its own; keep its state on a named entity, or derive it from `time()`.
- **A script is stopped after 2,000,000 operations** in one call (`Too many operations`), which catches endless
  loops.
- **A script is also stopped after 250 ms** in one `update(dt)`, and after 10 s in `init()` or `run_script`.
- **NaN and infinity are ignored.** `set_pos`, `move_by`, `set_rot`, `set_scale` and `set_velocity` do nothing when a
  number is not finite.
- **Requests are capped per frame**: 256 `cmd()` lines and 4,096 of each kind of engine request; more are dropped with
  a line in the log.
- **A scene holds at most 262,144 entities**; `spawn` and `scatter` fail beyond that. The renderer draws those big
  enough on screen, within `entity_budget`.
- **At most 200 log lines per frame** are kept from scripts.
- **Scripts are checked when installed.** `set_script` and `spawn_entity` refuse a script that does not compile
  and return the error. `lint_script {source}` checks that code compiles without installing it; it does not find
  calls with the wrong argument types, which only fail when they run. `list_scripts` shows every installed script with its last error.
- **Run-time errors go to the console log**, prefixed with `[script]`. An error is reported once per distinct
  message, and the script is called again next frame.
- **Scripts run every frame on the main thread.** Keep `update` cheap; hundreds of scripted entities are fine,
  tens of thousands are not.
- **`cmd()` prints.** Almost every console command prints a result line. Calling `cmd()` from `update()` writes a
  line every frame. Call it from `init()`, or behind a condition.
- **Scripts cannot read settings** such as the time of day. They can change them with `cmd("set ...")` and `cmd("time ...")`.
- **`dt` is capped at 0.1 s**, so in a stall the simulation runs slower than real time rather than taking a large step.

## Known problems

- **Floats are required** in `set_pos`, `move_by`, `set_rot`, `set_scale`, `set_color` and `set_emissive`
  (see [Types matter](#api-reference)). `spawn` accepts integers or floats.
- **`emit(name, data)` with an object map** (`#{...}`) delivers `data: null`. Strings and numbers arrive intact.
  This is an engine fault (`src/script.rs`).

## Examples

### Follow the player

An entity that glides towards the player and stops 3 m away. The entity must not use `snap_to_ground`.

```rust
fn update(dt) {
    let me = get_pos(ID);
    let you = player_pos();
    let dx = you[0] - me[0];
    let dz = you[2] - me[2];
    let dist = sqrt(dx * dx + dz * dz);
    if dist > 3.0 {
        let step = 2.5 * dt / dist;            // 2.5 m/s
        let x = me[0] + dx * step;
        let z = me[2] + dz * step;
        set_pos(ID, x, terrain_height(x, z) + 0.5, z);
    }
}
```

### Pick-up that counts itself

Uses `data` for state: the entity removes itself when the player comes close and adds one to a counter kept
on an entity named `score`.

```rust
fn update(dt) {
    let me = get_pos(ID);
    let you = player_pos();
    let dx = you[0] - me[0];
    let dz = you[2] - me[2];
    if dx * dx + dz * dz < 2.25 {              // within 1.5 m
        let board = find("score");
        if board >= 0 {
            let n = get_data(board, "count");
            if type_of(n) == "()" { n = 0; }
            set_data(board, "count", n + 1);
            log(`picked up: ${n + 1}`);
        }
        despawn(ID);
    }
}
```

### Spawn a ring of markers

`spawn` returns the new entity's id, so a script can build things and keep working with them. Run it once:

```rust
for i in 0..12 {
    let a = i.to_float() * 0.5236;                 // 30 degrees
    let x = player_pos()[0] + 8.0 * cos(a);
    let z = player_pos()[2] + 8.0 * sin(a);
    let id = spawn("cylinder", x, terrain_height(x, z) + 1.0, z);
    set_scale(id, 0.3, 2.0, 0.3);
    set_color(id, 0.9, 0.7, 0.2);
    add_tag(id, "marker");
}
tagged("marker").len()
```

### Tell an agent that something happened

```rust
fn update(dt) {
    if distance_to_player(ID) < 3.0 && get_data(ID, "seen") != true {
        set_data(ID, "seen", true);
        emit("player_found_beacon", "north beacon");
    }
}
```

An agent waiting in `poll_events {"types": ["script_event"], "timeout": 30}` receives
`{"type": "script_event", "name": "player_found_beacon", "data": "north beacon", ...}`.

### Day-night timelapse (global script)

[`examples/day_night_timelapse.rhai`](../examples/day_night_timelapse.rhai) runs one day every 96 seconds and
switches every entity tagged `lantern` off during daylight. It shows the two patterns above: commands in `init()`
only, and state derived from `time()`.

    load examples/day_night_timelapse.json

### Flicker

The lantern script used in [`examples/build_village.ps1`](../examples/build_village.ps1). Each lamp gets a
different phase from its own id:

```rust
fn update(dt) {
    let f = 0.5 + 0.5 * sin(time() * 9.0 + ID.to_float() * 1.7);
    set_color(ID, 1.0, 0.55 + 0.15 * f, 0.22);
}
```

## Trying things quickly

In the game console:

    script terrain_height(0.0, 0.0)
    script let p = player_pos(); p[1]
    script tagged("lantern").len()

Over the API (the result is a JSON-encoded string):

    autbot.exe call run_script "{\"source\":\"rand()\"}"
    "0.017641654082022118"
