# Making and shipping a game

A game made with Autbot is a folder with a `game.json`, its scenes, and anything else it uses (scripts in the
scenes, `.wav` sounds, `.glb` models, images). `autbot package` turns that folder into a folder you can give to
players: the engine executable named after your game, launchers, a README and the Autbot licence. The packaged game
opens straight into its start scene, after the "Made with Autbot" splash the licence requires.

## 1. Make the game folder

From an agent, once the world looks right:

    create_game {dir: "games/woodcutter", name: "Woodcutter"}

This writes `games/woodcutter/game.json` and saves the current world as `games/woodcutter/scenes/start.json`,
along with the destruction profile and any game actions (`define_action`). The files the world uses come along at the
same paths: models with their textures, `.bin` files and import records, sounds, `.rhai` files, prefabs, cutscenes and
voices named by the scene, its scripts or each other, and everything in `missions/` and `gameplay/`. The answer lists
`missing_files`: what is named but was not found. Two things to copy by hand: vehicle mods (`mods/`), and files whose
names a script puts together from parts. Or write the folder by hand.

## 2. game.json

```json
{
  "name": "Woodcutter",
  "version": "1.0.0",
  "description": "Fell a forest before winter.",
  "start_scene": "scenes/start.json",
  "window_title": "Woodcutter",
  "preset": "high",
  "agent_api": false,
  "admin": false,
  "destruction": "survival",
  "actions": [{"name": "interact", "bindings": ["key:e", "pad:west"], "doc": "use things"}]
}
```

| Field | Default | Meaning |
| --- | --- | --- |
| `name` | (required) | the game's name; also names the executable (`woodcutter.exe`) |
| `version`, `description` | `0.1.0`, empty | shown in the README |
| `start_scene` | `scenes/start.json` | the scene the game opens with, inside the folder |
| `window_title` | the name | |
| `preset` | the player's choice | quality on first start (`low` ... `extreme`, `auto`) |
| `agent_api` | `false` | keep the agent API on in the shipped game (for AI companions or mods) |
| `admin` | `false` | allow `fly`, `noclip`, `tp` and other admin console commands |
| `destruction` | `light` | destruction profile |
| `actions` | none | game actions with their default bindings (see [INPUT.md](INPUT.md)) |

Unknown fields are refused, so typing mistakes are caught. `check_game {dir}` checks everything, including that
the start scene exists, and lists `missing_files`: models, sounds and scripts its scenes and data name but the folder
does not have.

## 3. Try it

    autbot --game games/woodcutter

The game folder becomes the working folder, so its scenes, sounds, saves (`saves/`) and the player's settings
(`autbot_settings.json`) all live in it. `autbot headless --game games/woodcutter` runs it for agents (the API
is always on headless).

## 4. Package it

    autbot package --game games/woodcutter --out dist/woodcutter

or `package_game {game, out}` from an agent. The output folder must be new, empty, or an earlier package of the
same game; it must not be inside the game folder. Saves, screenshots, captures, caches, the settings file, logs and
`.git` are left out. Packaging again into the same folder removes files the game no longer has and keeps a player's
saves there. The package contains:

| File | |
| --- | --- |
| `woodcutter.exe` (Windows) or `woodcutter` | the engine; it finds `game.json` beside itself and starts the game |
| `Play Woodcutter.bat` (Windows), `play.sh`, `Play Woodcutter.command` (macOS) | launchers |
| `game.json`, `scenes/` and the rest of the game | |
| `README.txt`, `AUTBOT_LICENSE.txt` | |

A package is for one system. To package for another, take the engine executable from that system's release
package and pass it: `autbot package --game ... --out ... --exe autbot.exe --target windows`.
Zip the folder to share it.
