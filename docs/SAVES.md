# Save games

Autbot saves games into named **slots** in the `saves/` folder next to your settings file. A save is the whole
world, exactly as a scene file holds it (universe, terrain edits, entities, scripts, felled trees, roads and
buildings, the player), plus play time and where you were. It does **not** hold your quality and display
settings: loading a save keeps the quality you chose on this machine.

## Playing

| Key or menu entry | What it does |
| --- | --- |
| `F5` | quicksave to the `quicksave` slot |
| `F9` | quickload the `quicksave` slot |
| Esc menu: **Quicksave (F5)** | the same as `F5`; shows "saved" or why it failed |
| Esc menu: **Load last save** | loads the newest save of any slot (autosave included) |

A game window **autosaves** every 5 minutes of play to the `autosave` slot. Time spent paused or in the menu
does not count. Headless engines and agent runs do not autosave unless asked.

Autosaves and `F5` do not stop the game: the world is copied in a moment and written in the background. The slot
keeps the previous save until the new file is complete, so a crash or a full disk never costs both. Loading, listing
or quitting waits for a save that is still being written. `save_game` returns when the file is there.
A save can be up to 1 GB; a larger world is refused rather than cut short.

Console:

    quicksave | quickload
    savegame [slot] [note]        save to a slot (default quicksave)
    loadgame [slot]               load a slot (default: the newest save)
    saves                         list saves
    autosave [minutes|off]        change or show the autosave interval

## Agents

| Tool | What it does |
| --- | --- |
| `save_game {slot?, note?}` | save; returns the path, play time and position |
| `load_game {slot?}` | load (default: the newest save); returns warnings, if any |
| `list_saves` | every save, newest first, and the autosave interval |
| `delete_save {slot}` | delete one save |
| `set_autosave {minutes}` | 0 turns autosave off |

Events: `game_saved {slot, path}`, `game_loaded {slot}`.

A good habit before a risky change: `save_game {slot: "before-village"}`, make the change, look at it, and
`load_game {slot: "before-village"}` if it went wrong. `scene_snapshot` and `scene_diff` are the in-memory
equivalent for comparing.

Slot names are 1 to 64 letters, digits, `-` or `_` (not a name Windows keeps for itself, such as `con` or `nul`). At most 500 saves are kept in the folder.

## The file

`saves/<slot>.json`:

```json
{
  "autbot_save": 2,
  "slot": "quicksave",
  "note": "",
  "saved_at": 1765012345,
  "engine_version": "0.1.0",
  "play_seconds": 512.3,
  "body": "Terra",
  "position": [120.5, 64.2, -40.0],
  "day": 3,
  "time_of_day": 14.2,
  "scene": { "...": "the same as get_scene, without quality and display settings" }
}
```

`autbot_save` is the format version. An engine refuses saves from a newer format with a clear message;
older formats are migrated when they are loaded. Files are written to a temporary file first and then renamed,
so a crash while saving cannot damage an existing save.

Format 2 added world streaming: the scene lists every entity, also those unloaded into the world store for far
cells (in RAM or spilled to disk), and a `world` section with each cell's last visit on the simulation clock.
Everything stays in this one file, written without indentation once it holds more than 5,000 entities. Format 1
saves load unchanged. See [WORLD_STREAMING.md](WORLD_STREAMING.md).

The `scene` part can be loaded on its own with `load_scene {scene: ...}`, and any scene can be turned into a save
by wrapping it like this.
