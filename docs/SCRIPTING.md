# Scripting

Gameplay is written in [Rhai](https://rhai.rs/book/), a small scripting language with a syntax close to
JavaScript and Rust. Scripts are plain text. They are stored inside scene files, so an agent can write, attach and
change behaviour without rebuilding the engine.

<!-- UPDATE-AFTER-MERGE: the planet branch adds procgen and gravity/body functions and may change
     position types; the audit branch may fix spawn() and add functions. Re-list the registered
     functions from src/script.rs (`register_fn` calls) and re-run every example on this page. -->

## Three ways to run script code

| Kind | How to create it | When it runs |
| --- | --- | --- |
| **Entity script** | The `script` field of an entity (`spawn`, `update_entity`, or the scene file). | `init()` once, then `update(dt)` every frame, with `ID` set to the entity's id. Removed with the entity. |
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

    autbot.exe call spawn "{\"mesh\":\"cube\",\"script\":\"fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], terrain_height(p[0], p[2]) + 1.5 + sin(time() * 2.0) * 0.3, p[2]); let r = get_rot(ID); set_rot(ID, r[0] + dt * 90.0, 0.0, 0.0); }\"}"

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
| `set_scale(id, x, y, z)` | | Set the scale. |
| `set_color(id, r, g, b)` | | Set the colour, each 0 to 1. |
| `despawn(id)` | | Delete the entity. A script may despawn its own entity. |
| `find(name)` | id or -1 | The first entity with that exact name. |
| `tagged(tag)` | array of ids | All entities that have the tag. |
| `get_data(id, key)` | value or `()` | Read one key of the entity's `data` object. Missing keys give `()` (Rhai's "nothing"). |
| `set_data(id, key, value)` | | Write one key. Numbers, booleans, strings and arrays are stored; other values are stored as null. If `data` was not an object it becomes one. |

There is no function to read an entity's scale, colour, name or tags, to change `emissive`, `mesh` or `collider`,
or to create an entity (see [Known problems](#known-problems)). Use `cmd()` or the agent API for those.

### World and player

| Function | Returns | Description |
| --- | --- | --- |
| `player_pos()` | `[x, y, z]` | Position of the player's feet. |
| `distance_to_player(id)` | float | Distance from the entity's stored position to the player's feet; -1.0 if the entity does not exist. Not meaningful for `snap_to_ground` entities, whose stored `y` is a height above ground. |
| `terrain_height(x, z)` | float | Ground height at a point, including terrain edits. |
| `time()` | float | Seconds of simulated time since the engine started. This is not the time of day. |
| `rand()` | float | Pseudo-random number in [0, 1). The sequence is the same on every run. |

### Engine

| Function | Description |
| --- | --- |
| `log(text)` | Print a line to the console, prefixed with `[script]`. Read it with `console_log`. |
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
  loops. Function calls can nest 64 deep.
- **Errors go to the console log**, prefixed with `[script]`, for example
  `[script] script 'entity:3' update error: ...`. A script with a compile error does not run at all. A runtime
  error is reported once per distinct message, and the script is called again next frame.
- **Scripts are compiled once** and cached until their source changes.
- **Scripts run every frame on the main thread.** Keep `update` cheap; hundreds of scripted entities are fine,
  tens of thousands are not.
- **`cmd()` prints.** Almost every console command prints a result line. Calling `cmd()` from `update()` writes a
  line every frame and pushes everything else out of the 400-line console log. Call it from `init()`, or behind a condition.
- **Scripts cannot read settings** such as the time of day. They can change them with `cmd("set ...")` and `cmd("time ...")`.

## Known problems

- **`spawn(mesh, x, y, z)` does not work.** The engine registers this function, and `describe` lists it, but `spawn`
  is a reserved word in Rhai, so any script that uses it fails to compile:
  `'spawn' is a reserved keyword`. Use the console command instead:

  ```rust
  cmd("spawn cube 10.0 60.0 20.0");   // absolute x y z; the new entity's id is not returned
  ```

  To find the new entity afterwards, use `find("cube_<id>")` if you know the id, or spawn through the agent API,
  which lets you set a name and tags.
- **`dt` is capped at 0.1 s**, so in a stall the simulation runs slower than real time rather than taking a large step.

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
