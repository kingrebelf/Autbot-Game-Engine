# Missions

Missions are data. A mission is a graph of named nodes joined by `next` links, written in JSON, loaded from a
game's `missions/` folder or sent by an agent with `create_mission`. The engine walks the graph while the player
plays: objectives wait for goals, dialogue waits for a choice, branches test the game state, and the mission ends
in one of its endings or fails. Changing a mission means editing a file (the engine reloads it within a second)
or calling a tool, never changing Rust code or rebuilding the engine.

![A mission in the visual mission editor](images/mission_editor.jpg)

```
              MISSION START
                    |
            Meet the contact            objective  (reach the diner)
                    |
             Play cinematic             cinematic
                    |
              Player choice             dialogue   (choices)
              +-----+-----+
              |           |
         Help driver   Walk away        action     (faction, reputation, unlocks)
              |           |
         Start chase   Lose trust       objective / action
              |           |
         Reach garage  New objective    objective  (timed)
              +-----+-----+
                    |
           Update world state           action
                    |
             Save checkpoint            checkpoint
                    |
                  End                   end        (rewards)
```

That flow is `examples/crime-city/missions/` (`meet_the_contact` leads to `the_chase` or `new_work`, both lead to
`garage_payday`).

## A mission

```json
{"id": "meet_contact", "title": "Meet the Contact", "category": "story", "giver": "Ruth",
 "start_when": {"near": [40, 0, -30], "radius": 8},
 "start": "go",
 "nodes": {
  "go":    {"type": "objective", "text": "Meet Ruth at the diner", "goals": [{"reach": [40, 0, -30], "radius": 6}], "next": "intro"},
  "intro": {"type": "cinematic", "name": "diner_intro", "seconds": 6, "next": "talk"},
  "talk":  {"type": "dialogue",
            "lines": [{"speaker": "Ruth", "text": "The driver needs help. Are you in?", "mood": "worried"}],
            "choices": [{"text": "Help the driver", "next": "chase", "actions": [{"do": "faction", "faction": "drivers", "amount": 10}]},
                        {"text": "Walk away", "next": "lose_trust"}]},
  "chase": {"type": "objective", "text": "Reach the garage before they catch you",
            "goals": [{"reach": [400, 0, 90], "radius": 8}], "time_limit": 120, "next": "safe"},
  "lose_trust": {"type": "action", "actions": [{"do": "reputation", "axis": "ruth_trust", "amount": -20}], "next": "new_job"},
  "new_job": {"type": "objective", "text": "Find other work", "goals": [{"event": "job_taken"}], "next": "safe"},
  "safe":  {"type": "checkpoint", "name": "garage", "save": true, "next": "done"},
  "done":  {"type": "end", "outcome": "finished", "actions": [{"do": "money", "amount": 500}, {"do": "xp", "amount": 100}]}
 }}
```

`nodes` may also be a list of nodes with an `id` each; then `start` defaults to the first.

### Mission fields

| Field | Meaning |
| --- | --- |
| `id` | letters, digits, `_`, `-`, `.` (also the file name `missions/<id>.json`) |
| `title`, `description`, `category`, `giver` | for the journal and HUD |
| `start` | the first node |
| `nodes` | the graph |
| `requires` | a [condition](GAMEPLAY.md#conditions): the mission is available only while it holds (dependencies: `{"mission": "intro"}`) |
| `locked` | hidden until an `unlock_mission` action |
| `start_when` | starts by itself when available and this holds (a marker: `{"near": [x, y, z], "radius": 4}`; `true`: at once) |
| `repeatable` | can be played again after it ends |
| `fail_if` | `[{"if": condition, "reason": "Ruth was hurt"}]`, checked every frame |
| `time_limit` | seconds for the whole mission |
| `on_start`, `on_complete`, `on_fail` | [actions](GAMEPLAY.md#actions) |
| `retry` | `checkpoint` (default), `start` or `none` |
| `editor` | node positions from the visual editor (ignored by the game) |

### Nodes

| Type | Fields | What happens |
| --- | --- | --- |
| `objective` | `text`, `goals`, `mode` (`all`/`any`), `next`, `actions` (on start), `on_complete`, `time_limit`, `on_timeout`, `fail_if`, `marker` | waits until the goals are met. In `any` mode the first goal met wins and its own `next` (if it has one) picks the way on: the same objective can be solved by stealth or by force. Without `on_timeout` running out of time fails the mission. |
| `dialogue` | `lines` (`speaker`, `text`, `seconds`, `mood`, `voice`), `choices` (`text`, `next`, `if`, `actions`), `next`, `choice_seconds`, `default_choice` | shows the lines one after another (each for its `seconds`, by default from its length; the player can skip), then offers the choices whose `if` holds, or goes to `next`. `choice_seconds` makes a timed decision that takes `default_choice`. |
| `branch` | `cases` (`if`, `next`), `else` | the first case that holds wins |
| `action` | `actions`, `next` | does things at once |
| `wait` | `seconds`, `next` | a pause |
| `checkpoint` | `name`, `save`, `next` | a retry point: the game state (money, items, variables, wanted level...) is kept, and `retry` comes back here. `save: true` also writes the save slot `checkpoint`. |
| `cinematic` | `name`, `seconds`, `actions`, `skippable`, `next` | raises `cinematic_started` {name, seconds} and plays the cutscene of that name if there is one (`cinematics/<name>.json`, see [CINEMATICS.md](CINEMATICS.md)), then waits `seconds` or until the cutscene ends (`cutscene_finished`, or a `cinematic_finished` event with that name); give `seconds` at least the cutscene's length |
| `random` | `options` (`weight`, `next`) | a weighted random pick (the simulator follows every option) |
| `fail` | `reason` | fails the mission |
| `end` | `outcome`, `actions` | completes the mission with this ending; alternate endings are several `end` nodes |

### Goals

Each goal sets exactly one of:

| Goal | Met when |
| --- | --- |
| `{"reach": [x, y, z], "radius": 5}` | the player is within `radius` metres (horizontal) |
| `{"reach_actor": "ruth", "radius": 3}` | the player is near an actor with that tag |
| `{"event": "item_bought", "where": {"item": "pistol"}, "count": 1}` | that game or engine event happened `count` times with matching fields (`tag` also matches a `tags` list) |
| `{"kill": "triad", "count": 3}` | actors with that tag were killed |
| `{"item": "package", "count": 1}` | the player carries that many |
| `{"interact": "back_door"}` | the player used that interaction |
| `{"when": condition}` | the condition holds (`{"wanted": 0}`: lose the police) |
| `{"survive": 60}` | that many seconds passed |

Any goal can have `text` (shown on the HUD), `next` (for `any` mode), and `optional: true` with `bonus_var` (a
bonus objective that does not hold up the mission).

## Playing missions

| Tool | What it does |
| --- | --- |
| `list_missions` | every mission with its state (available, locked, active, done, failed) and the journal |
| `start_mission {id, force?, autoplay?, choices?}` | start one |
| `mission_state {id?}` | what the player sees: objective, goals with distance, time left, dialogue line and choices; the path so far |
| `mission_choose {index}` | pick a dialogue choice (the player presses `1`-`4`, or left, right and down on the d-pad) |
| `mission_skip {id?}` | skip a line, wait or cinematic (`Enter` or the right bumper) |
| `stop_mission {id}` | stop without an ending |
| `retry_mission {id}` | after a failure: back to the last checkpoint with the game state as it was there |

Events for agents and scripts (`poll_events`): `mission_started`, `mission_node`, `objective_started`,
`objective_progress`, `objective_completed`, `objective_timeout`, `bonus_met`, `dialogue_line` {speaker, text,
mood, voice, seconds}, `dialogue_choices`, `choice_made`, `cinematic_started`, `cinematic_ended`,
`checkpoint_reached`, `mission_completed` {outcome, path, seconds}, `mission_failed` {reason}, `mission_retried`,
`mission_unlocked`, `mission_stopped`, `mission_warning`.

Several missions can run at once (32 at most); the HUD follows the latest started.

## Building missions as an agent

| Tool | What it does |
| --- | --- |
| `create_mission {mission, save?}` | add or replace a mission; it is validated first (errors refuse it, warnings come back). `save: true` writes `missions/<id>.json`. |
| `update_mission {id, nodes?, set?, save?}` | change some nodes (null removes one) or top-level fields |
| `get_mission {id}` | the whole graph |
| `delete_mission {id, file?}` | unload it (and delete the file) |
| `validate_mission {mission or id}` | the static check (below) |
| `simulate_player {mission or id, campaign?, live?}` | play every branch automatically (below) |
| `mission_graph {id, format}` | the graph as a Mermaid flowchart or Graphviz DOT |

A designer's loop: write the mission, `validate_mission`, `simulate_player`, fix, `create_mission {save: true}`,
`start_mission`, look with `screenshot` and `mission_state`.

### validate_mission

Finds, without playing: links to nodes that do not exist; nodes nothing leads to; dead ends and loops with no way
out (nodes from which no `end` or `fail` can be reached); missions that can only fail; objectives without goals,
goals with several kinds or none, zero counts or radii, `survive` longer than the time limit; dialogue without
lines, choices or `next`, choices that are all conditional; branches without `else`; items, factions, crimes,
weapons, properties, contacts, activities or missions that are not defined (and items no action ever gives);
missions that require each other in a circle.

### simulate_player

Plays the mission headless, in moments, down every branch: each dialogue choice, each random option, each goal
of an `any` objective, success and timeout of timed objectives, and both ways of a branch whose condition depends
on the world (where the player is, the time, a script). It uses the real mission runtime and gameplay rules on a
copy of the game state, and stands in for the world: it walks to markers, raises the events goals wait for, kills
the targets. It reports every path (choices, nodes, outcome or failure, seconds, money, XP and items gained,
`action_failed` problems such as buying with too little money), which endings were reached and which never are,
node and choice coverage, and stuck paths (a goal that can never be met: an item nobody gives, a condition that
nothing can make true).

`campaign: true` plays every loaded mission in the order their requirements allow, carrying the game state from
one to the next and trying each ending of a mission so missions behind either choice are reached; it reports
missions that can never become available.

`live: true` plays the mission for real in the running engine instead (the auto-player): it teleports the player
to markers, takes the given `choices` (then the first offered), skips lines, waits and cinematics, and stands in
for goals it cannot do itself (listed in `mission_state` as `simulated`). Watch it with `screenshot`, or wait for
`mission_completed` with `poll_events`.

## The visual mission editor

With the engine running, open **http://127.0.0.1:7777/missions/editor** in a browser (the file is
`tools/mission-editor/index.html`; it also works opened straight from disk, without the engine, for importing and
exporting JSON).

- The mission as a graph: nodes coloured by type, edges labelled with the choice, case or goal that takes them.
  Drag nodes to arrange them (positions are kept in the mission's `editor` field).
- Click a node to edit it in the inspector: type-specific fields, plus the raw JSON. Add, delete and rename nodes;
  drag from a node's output port to another node to link them.
- **Check** runs the validator, **Simulate** plays every branch and paints nodes nobody reaches red; **Save to engine**
  writes `missions/<id>.json` (the running game picks it up), **Play** starts it in the engine.
- Undo and redo (`Ctrl+Z`, `Ctrl+Y`), open and save files, paste JSON.

## Files and hot reload

A game folder:

```
my-game/
  game.json
  scenes/start.json
  gameplay/definitions.json      items, shops, factions, crimes, weapons, contacts, activities...
  missions/meet_contact.json     one mission per file
  missions/the_chase.json
```

The engine loads `gameplay/*.json` and `missions/*.json` when it starts and checks every second for changed
files: edit a mission in any text editor (or the visual editor) and the running game uses it at once. A mission
that is running when its file changes carries on (from the start, if its current node was removed). Load errors
are printed in the console, reported as a `gameplay_reloaded` event and listed by `list_missions`.

Missions and the rest of the gameplay state are saved with save games (`F5`) and scenes.
