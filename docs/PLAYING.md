# Playing

Controls, movement rules, the console and every console command.

<!-- UPDATE-AFTER-MERGE: the audit branch adds an in-game help overlay and an Esc menu, and the
     planet branch changes gravity and "up". Re-check the key table, the Esc behaviour, the movement
     numbers and the command list (run `help` in the merged build and compare). -->

## Controls

| Key | On foot | Flying / noclip |
| --- | --- | --- |
| Mouse | look | look |
| W / S | forward / back | forward / back along the view direction |
| A / D | left / right | left / right |
| Shift (left or right) | run | 6x speed |
| Space | jump | up |
| Left Ctrl or C | | down |
| Mouse wheel | | change flying speed (2 to 2000 m/s, 20 % per notch) |
| F | switch to flying | switch back to walking |
| N | switch to noclip | switch back to walking |
| ` (backtick) or T | open the console | |
| F1 | HUD on / off | |
| F2 | save a screenshot | |
| Esc | release the mouse | |
| Left click | capture the mouse again | |

The mouse is captured when the game starts and released when the window loses focus.
Mouse sensitivity scales with the field of view, so zooming in (`set fov 30`) also slows the look speed.

## Movement

| | Value | Change it with |
| --- | --- | --- |
| Walk speed | 4 m/s | `speed walk 5` |
| Run speed | 9 m/s | `speed run 12` |
| Jump speed | 6 m/s upward (about 0.9 m high) | `speed jump 8` |
| Flying speed | 40 m/s | `speed 100` or the mouse wheel |
| Gravity | 19.6 m/s2 | fixed |
| Eye height | 1.72 m | fixed |

- **Walk mode** follows the terrain. Tree trunks, rocks and solid entities block you. Slopes steeper than about
  52 degrees slide you back down. In water deeper than 1.2 m you float at the surface and move more slowly.
- **Fly mode** ignores gravity but still cannot go below the ground or far below the water surface.
- **Noclip mode** is flying with no limits; you can pass through the ground.

The position shown on the HUD and used by commands is the position of your feet.

## The console

Press `` ` `` or `T`. The game keeps running but your movement keys are ignored while it is open.

| Key | Action |
| --- | --- |
| Enter | run the line |
| Up / Down | previous / next line from the history |
| Backspace | delete a character |
| Esc or ` | close the console |

Commands are words separated by spaces. A leading `/` is allowed (`/time 12`). The command name is not
case-sensitive. The last 14 lines of output are visible; older output can be read through the agent API (`console_log`).

Every command here can also be sent by an agent (`command {line}`), by a script (`cmd("...")`) and from a shell:

    autbot.exe call command "{\"line\":\"time 18\"}"

## Admin commands

The game starts in admin mode. `admin off` disables the commands marked **admin** below until `admin on`.
The `F` and `N` keys run `fly` and `noclip`, so they stop working too.

## Command reference

### Movement

| Command | Admin | What it does | Example |
| --- | --- | --- | --- |
| `fly` | yes | Toggle fly mode. | `fly` |
| `noclip` | yes | Toggle noclip mode. | `noclip` |
| `walk` | | Back to walk mode. | `walk` |
| `speed <m/s>` | yes | Set the flying speed and print all four speeds. | `speed 120` |
| `speed walk\|run\|jump <v>` | yes | Set the walk, run or jump speed. | `speed run 14` |
| `tp <x> <z> [y]` (also `teleport`) | yes | Move to world x, z. Without `y` you land 1 m above the ground. | `tp 920 60` |
| `up [metres]` | yes | Rise by that many metres (default 100) and switch to fly mode. | `up 300` |
| `look <yaw> [pitch]` | | Face a direction in degrees. Yaw 0 is north (-Z), 90 is east (+X). | `look 90 -10` |
| `pos` | | Print position, facing and the ground height under you. | `pos` |
| `respawn` | | Return to the default spawn point near the world centre. | `respawn` |

### Time, quality and settings

| Command | What it does | Example |
| --- | --- | --- |
| `time [hours]` | Set the time of day (0 to 24); without a number, print it. | `time 18.5` |
| `timescale <x>` | Game seconds per real second for the day cycle. 0 stops the sun; 3600 is one hour per second. | `timescale 600` |
| `preset <name>` | Apply `low`, `medium`, `high` or `ultra`. | `preset ultra` |
| `set <key> <value>` | Change one setting. | `set tree_distance 6000` |
| `get <key>` | Print one setting. | `get fov` |
| `settings` | Print all settings as JSON. | `settings` |
| `seed <n>` | Generate a different world and respawn. Terrain edits and entities stay where they were. | `seed 42` |
| `hud` | Toggle the HUD. | `hud` |

The settings are listed in [SETTINGS.md](SETTINGS.md).

### Building

| Command | Admin | What it does | Example |
| --- | --- | --- | --- |
| `spawn <mesh> [x y z]` | | Create an entity. Without coordinates it appears 5 m in front of you, half a metre above the ground. With coordinates, `y` is the absolute height. | `spawn sphere` |
| `delete <id>` (also `despawn`) | | Remove an entity. | `delete 12` |
| `entities` | | List entities: id, name, mesh, position. | `entities` |
| `flatten [radius] [height]` | yes | Flatten the ground around you (default radius 20 m, default height: where you stand) and remove vegetation there. | `flatten 30` |
| `raise [radius] [height]` | yes | Raise the ground around you (default 20 m radius, 5 m high). A negative height digs. | `raise 15 -3` |
| `clear [radius]` | yes | Remove vegetation around you without changing the ground. | `clear 40` |
| `undo_terrain` | | Remove the most recent terrain edit. | `undo_terrain` |

Meshes: `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:oak`, `tree:birch`, `tree:pine`, `tree:spruce`,
`tree:bush`, `tree:fern`, `tree:rock`, or the path of a `.gltf` / `.glb` file.
Terrain edits made from the console blend out over a distance of half the radius.

### World information

| Command | What it does | Example |
| --- | --- | --- |
| `census [radius]` | Count vegetation by species within the radius (default 100 m). Only tiles that are currently loaded are counted. | `census 50` |

Example output: `within 50 m: oak 427, birch 0, pine 0, spruce 0, bush 320, fern 904, rock 22`

### Scripts and scenes

| Command | What it does | Example |
| --- | --- | --- |
| `script <code>` (also `eval`) | Run one line of Rhai and print the result. | `script terrain_height(0.0, 0.0)` |
| `save <file.json>` | Save settings, terrain edits, entities, scripts and the player to a file. The folder must exist. | `save my_world.json` |
| `load <file.json>` | Load a scene file. | `load examples/village_meadow.json` |

See [SCRIPTING.md](SCRIPTING.md) and [SCENES.md](SCENES.md).

### Utility

| Command | What it does |
| --- | --- |
| `screenshot [path]` (also `shot`) | Save the current view at the window size, without the HUD. Default: `screenshots\shot_<n>.png`. |
| `admin on\|off` | Enable or disable the admin commands. |
| `cls` (also `clearlog`) | Clear the console output. |
| `help` | List the commands. |
| `quit` (also `exit`) | Close the engine. |

## Things worth knowing

- File paths cannot contain spaces in console commands, because the line is split at spaces.
- `set msaa <n>` is stored but has no effect while the engine is running. Anti-aliasing is fixed at start-up;
  use `--set msaa=1` on the command line instead.
- `seed` keeps your terrain edits and entities, which will usually no longer fit the new landscape. Load an
  empty scene or restart to begin clean.
- At night the picture is brightened heavily so the world stays visible; it looks more like fog than darkness.
  The lighting rebuild will replace this.
