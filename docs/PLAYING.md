# Playing

Every control, the menu, and every console command.

## Contents

- [Controls](#controls)
- [The menu](#the-menu)
- [Movement modes](#movement-modes)
- [To orbit, the moon and other planets](#to-orbit-the-moon-and-other-planets)
- [The console](#the-console)
- [Command reference](#command-reference)
- [Things worth knowing](#things-worth-knowing)

## Controls

| Key | Action |
| --- | --- |
| Mouse | look around |
| `W` `A` `S` `D` | move |
| `Shift` | run on foot (sprint in third person); 6x speed when flying |
| `Space` | jump on foot; swim up in water; up when flying |
| `Ctrl` or `C` | dive and swim down in water; down when flying |
| Left mouse button | swing the axe: chop the tree you face (it falls away from you), or cut a fallen tree into logs |
| `Tab` | first / third person (see [CHARACTER.md](CHARACTER.md)) |
| Right mouse button (hold) | third person: aim over the shoulder |
| `Alt` (hold) | third person: walk slowly |
| `Q` | third person: camera to the other shoulder |
| Mouse wheel | flying speed; in third person on foot, camera distance |
| `F` | fly on / off |
| `N` | noclip on / off (fly through everything) |
| `Esc` | menu; `Esc` again resumes |
| `F1` | Autbot Studio, the visual editor (see [STUDIO.md](STUDIO.md)) |
| `H` | controls screen |
| `F2` | screenshot to `screenshots\` |
| `F3` | statistics display (HUD) on / off |
| `F5` / `F9` | quicksave / quickload (see [SAVES.md](SAVES.md)) |
| `F11` | fullscreen on / off |
| `` ` `` (backtick) or `T` | console; Enter runs a command, `Esc` closes it |
| `Ctrl+Z` / `Ctrl+Y` | undo / redo the last change to the world (`Ctrl+Shift+Z` also redoes); see [EDITING.md](EDITING.md) |

Every key can be rebound and a gamepad works too: see [INPUT.md](INPUT.md) (console: `bindings`, `bind jump key:space pad:a`).

The controls screen is shown at every start until you turn that off in the menu ("Show controls at startup")
or start with `--no-help`.

## The menu

`Esc` opens the menu and releases the mouse. Use the arrow keys to select and change values and Enter to choose.

| Entry | What it does |
| --- | --- |
| Resume | back to the game |
| Quicksave (F5) | save to the quicksave slot |
| Load last save | load the newest save (quicksave, autosave or a named slot) |
| Quality | low, medium, high, ultra, extreme |
| Resolution | window size |
| Fullscreen | on / off (same as `F11`) |
| Time of day | hour at the home site |
| Field of view | degrees |
| VSync | on / off; takes effect after a restart |
| Stats HUD | on / off (same as `F3`) |
| Volume | master volume in steps of 10% |
| Show controls at startup | on / off |
| Controls and commands... | the controls screen |
| Quit | close the engine |

Choices are saved to `autbot_settings.json` and used at the next start.

## Movement modes

| Mode | Enter with | Behaviour |
| --- | --- | --- |
| walk | default; `F` again; `walk` | Walk 4 m/s, run 9 m/s, jump. Gravity of the body you are on. You collide with the ground, tree trunks, rocks and entities. In water up to chest height you wade; deeper you float and swim (1.8 m/s, 2.6 with `Shift`), pull yourself up onto low ledges, rafts and boats, dive with `Ctrl` or by swimming forward while looking down, and under water you swim where you look. |
| fly | `F`; `fly` | No gravity. Base speed 40 m/s, changed with the mouse wheel or `speed N`; 6x with `Shift`. Above 1,500 m the speed grows with height, so space is seconds away. |
| noclip | `N`; `noclip` | Fly, without collision. |
| orbit | `orbit` | Free fall on a circular orbit. The movement keys are thrusters. Touching the ground puts you back on foot. |

**Third person.** `Tab` (or `view 3p`) shows your character from behind the shoulder. On foot it moves where the
camera looks and turns to face its way: jog by default (4.2 m/s), `Shift` sprints (7 m/s), `Alt` walks, `Ctrl` or `C`
crouches, the right mouse button aims (the camera comes in over the shoulder and the character faces where you look),
`Q` swaps the shoulder and the mouse wheel zooms. Swimming, flying and vehicles work as in first person. Everything
about it: [CHARACTER.md](CHARACTER.md).

![Third person](images/third_person_forest.jpg)

## To orbit, the moon and other planets

**Up by hand.** Press `F`, look up, hold `Space` and `Shift`. Measured on the home planet: 60 km up after 30
seconds (black sky, curved horizon), 300 km after 40 seconds, 1,400 km after 50 seconds (the whole globe in
view). `Ctrl` and `Shift` bring you back down; slow down with the mouse wheel near the ground.

**Orbit by command.** `orbit` places you 80 km above Terra at 1,585 m/s; one lap takes 26 minutes. `orbit 20000`
orbits at 20 km. `fly` leaves orbit.

**Other bodies.** `bodies` lists them. `goto Selene` puts you on the moon (a sixth of the gravity, no air, black
sky), `goto Rust` on the desert planet, `goto Terra` back home. `goto Selene 10 20 5000` goes to latitude 10,
longitude 20, 5 km above the ground. You can also fly to the moon by hand; it is about 5,000 km away.

**Home.** `respawn`.

More about the star system: [UNIVERSE.md](UNIVERSE.md).

![The desert planet Rust](images/desert_planet.jpg)

## The console

Press `` ` `` or `T`, type a command, press Enter. `Esc` closes the console. A leading `/` is allowed
(`/time 12`), and command names are not case-sensitive. `help` lists the commands.

Every command can also be sent by an agent (`command {line}`), by a script (`cmd("...")`) and from a shell:

    autbot.exe call command "{\"line\":\"time 18\"}"

### Admin commands

The game starts in admin mode. `admin off` disables the commands marked **admin** below until `admin on`;
the `F` and `N` keys stop working too. This only limits the console and keys, not the agent API.

## Command reference

### Movement and travel

| Command | Admin | What it does | Example |
| --- | --- | --- | --- |
| `fly` | yes | Toggle fly mode. | `fly` |
| `noclip` | yes | Toggle noclip mode. | `noclip` |
| `walk` | | Back to walking. | `walk` |
| `speed <m/s>` | yes | Set the flying speed. | `speed 120` |
| `speed walk\|run\|jump <v>` | yes | Set the walk, run or jump speed. | `speed run 14` |
| `tp <x> <z> [y]` (also `teleport`) | yes | Move to a position in metres east (`x`) and south (`z`) of the body's spawn site. Without `y` you land on the ground. | `tp 1484 2825` |
| `tp ll <lat> <lon> [alt]` | yes | Move to a latitude and longitude in degrees, `alt` metres above the ground. | `tp ll 45 10 1000` |
| `goto <body> [lat lon [alt]]` | yes | Travel to a planet or moon; its spawn site by default. | `goto Selene` |
| `orbit [alt]` | yes | Free fall on a circular orbit `alt` metres up (default: a quarter of the body's radius). | `orbit 20000` |
| `bodies` | | List the bodies of the star system with radius, gravity and distance. | `bodies` |
| `up [metres]` | yes | Rise by that many metres (default 100) and switch to fly mode. | `up 300` |
| `look <yaw> [pitch]` | | Face a direction in degrees. Yaw 0 is north, 90 east. | `look 90 -10` |
| `view 1p\|3p\|iso\|top\|side [metres]` | | Camera: first person, third person (over the shoulder), or a 2.5D view. `view toggle` switches first and third (`Tab`). | `view 3p` |
| `shoulder` | | Third person: put the camera over the other shoulder (`Q`). | `shoulder` |
| `character` | | Print the character's state (grounded, speed, stance, action). | `character` |
| `pos` | | Print body, position, latitude and longitude, facing and ground height. | `pos` |
| `respawn` | | Return to the start position. | `respawn` |

### Time, quality and settings

| Command | What it does | Example |
| --- | --- | --- |
| `time [hours]` | Set the time of day at the home site (0 to 24); without a number, print it. | `time 18.5` |
| `timescale <x>` | Game seconds per real second for the day cycle. 0 stops the sun; 3600 is one hour per second. | `timescale 600` |
| `preset <name>` | Apply `low`, `medium`, `high`, `ultra` or `extreme`. | `preset ultra` |
| `set <key> <value>` | Change one setting. | `set tree_distance 6000` |
| `get <key>` | Print one setting. | `get fov` |
| `settings` | Print all settings. | `settings` |
| `seed <n>` | Generate a different world. | `seed 42` |
| `planet new <seed> [biome[:weight] ...]` | A new planet from a seed and a mix of biomes, in a few seconds. `planet biomes` lists the names. | `planet new 42 forest:3 tundra:1 desert:1` |
| `hud` | Toggle the HUD. | `hud` |

The settings are listed in [SETTINGS.md](SETTINGS.md).

### Building

| Command | Admin | What it does | Example |
| --- | --- | --- | --- |
| `spawn <mesh> [x y z]` | | Create an entity, in front of you or at the given position. | `spawn sphere` |
| `delete <id>` (also `despawn`) | | Remove an entity. | `delete 12` |
| `entities` | | List entities: id, name, mesh, position. | `entities` |
| `flatten [radius] [height]` | yes | Flatten the ground around you and remove vegetation there. | `flatten 30` |
| `raise [radius] [height]` | yes | Raise the ground around you. A negative height digs. | `raise 15 -3` |
| `clear [radius]` | yes | Remove vegetation around you without changing the ground. | `clear 40` |
| `undo_terrain` | | Remove the most recent terrain edit. | `undo_terrain` |

Meshes: `cube`, `sphere`, `cylinder`, `cone`, `plane`, `tree:<species>` (for example `tree:beech`; the 24 names
are in [VEGETATION.md](VEGETATION.md#the-24-archetypes)), or the path of a `.gltf` / `.glb` file.

### World information

| Command | What it does | Example |
| --- | --- | --- |
| `census [radius]` | Count vegetation by species within the radius (default 100 m). Only loaded tiles are counted. | `census 50` |

### Scripts and scenes

| Command | What it does | Example |
| --- | --- | --- |
| `script <code>` (also `eval`) | Run one line of Rhai and print the result. | `script terrain_height(0.0, 0.0)` |
| `save <file.json>` | Save the universe, settings, terrain edits, entities, scripts and the player to a file. Folders are created. | `save scenes/my_world.json` |
| `load <file.json>` | Load a scene file. | `load examples/village_meadow.json` |

See [SCRIPTING.md](SCRIPTING.md) and [SCENES.md](SCENES.md).

### Utility

| Command | What it does |
| --- | --- |
| `screenshot [path.png]` (also `shot`) | Save the current view. Default: a new file in `screenshots\`. |
| `controls` (also `keys`) | Show the controls screen. |
| `menu` | Open the menu. |
| `pause`, `resume` | Stop and continue the simulation. |
| `admin on\|off` | Enable or disable the admin commands. |
| `version` | Engine version and the graphics card in use. |
| `cls` (also `clearlog`) | Clear the console output. |
| `help` | List the commands. |
| `quit` (also `exit`) | Close the engine. |
| `destroy [static\|light\|survival\|sandbox\|warfare\|arcade]` | What can break in this game ([DESTRUCTION.md](DESTRUCTION.md)). |
| `swing` (also `chop`) | Swing the axe at the tree, object or wall in front of you. |
| `explode [kg] [metres]` | Set off that much TNT where you look. |
| `smash` | Break what you look at. |
| `fell` | Fell the tree in front of you at once. |

## Things worth knowing

- File paths cannot contain spaces in console commands, because the line is split at spaces.
- `set msaa <n>` and VSync take effect after a restart; the console says so.
- `seed` and `set planet_radius` keep your terrain edits and entities, which will usually no longer fit the new
  landscape.
- `load` with a scene that contains settings replaces your current settings, including quality. Choose the
  quality again afterwards (`preset high`).
- With the `ultra` or `extreme` quality, `goto` another body can stop the engine. Switch to `high` first; see
  [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
- `time` sets the hour at the home site. Elsewhere on the planet, and on other bodies, the local time of day differs.
