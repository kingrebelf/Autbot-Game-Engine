# Editing: undo, transactions, workspaces and rollback

Every change to the world goes into a **change journal**, whoever makes it: an agent over MCP or HTTP, the Studio
editor, or the player at the console. From the journal you can undo and redo, group edits into transactions, take
back one agent's work while keeping everyone else's, and give agents their own regions of the world so they do not
build over each other.

The editor and agents use the same tools (`undo`, `history`, `rollback_changes`, ...), so anything the editor
can do, an agent can do, and the other way round.

![How a tool call is journaled](images/editing_journal.svg)

## What is recorded

A tool call that changes the world becomes one **change** in the journal, with:

- `seq`: its number (1, 2, 3...).
- `tool` and its parameters (big parameter lists, such as a 5000-call batch, are summarised).
- `author`: who made it. Every tool accepts an optional `_agent` parameter, for example `{"_agent": "builder-2"}`.
  Without it the author is `agent`; the console and Ctrl+Z use `player`.
- `workspace`: the workspace it belongs to (see below), from `_workspace` or the author's newest open workspace.
- `transaction`: the transaction it was made in, if any.
- what changed, as **before and after** of each thing:
  - entities, by id, live or unloaded in the world store (only the ones that changed; a 16,000-entity world costs a
    few milliseconds per call),
  - terrain edits,
  - global scripts, by name,
  - settings, key by key,
  - for tools that can change them: the star system (`set_terrain`, `define_body`, `load_scene`...) and the
    destruction layer (felled trees).

A call that changes nothing (a plan without `build`, a failed spawn) records nothing. Read-only tools (`get_state`,
`screenshot`, `query_entities`...) never do. Calls inside a `batch` belong to the batch, so a batch is one change.
Console commands typed by the player are recorded too (tool `console`).

`history` lists the journal, newest first:

```json
{"method": "history", "params": {"limit": 5}}
-> {"changes": [{"seq": 6, "tool": "batch", "author": "builder", "summary": {"entities": {"added": 18}},
                 "keys": ["entity:51", "entity:52", ...], "status": "active"}, ...],
    "can_undo": 6, "can_redo": 0, "bytes": 5464, "evicted": 0}
```

`history {seq: 6}` returns one change in full, with each thing before and after. `history {author: "builder"}`
and `{workspace: "harbour"}` filter. Each new change also raises the event `changed {seq, tool, action, author,
workspace}` (`poll_events {types: ["changed"]}`), which is how the Studio refreshes.

## Undo and redo

- `undo` takes back the last change; `undo {steps: 3}` the last three. A batch is one step, and so is a committed
  transaction.
- `redo` puts back what undo took, most recent first. Any new change clears what can be redone.
- In the game window: **Ctrl+Z** undoes, **Ctrl+Y** or **Ctrl+Shift+Z** redoes (not while the console is open).
  The console commands `undo [n]`, `redo [n]` and `history [n]` do the same.
- Undo restores things exactly: a deleted entity comes back with its original id, fields return to their old
  values, terrain edits come back or go, a removed script returns, a setting gets its old value, a loaded scene
  is unloaded.
- `undo {author: "builder-2"}` undoes that author's last step only. If someone else changed the same entity,
  terrain edit, script or setting since, it refuses and says who; `force: true` undoes anyway.

Physics and scripts move entities all the time. Those movements are not changes in the journal (no one called a
tool), and undo puts an entity back where it was when the change was made.

## Transactions

```json
{"method": "begin_transaction", "params": {"name": "build the harbour", "_agent": "builder"}}
... any number of calls with "_agent": "builder" ...
{"method": "commit_transaction", "params": {"_agent": "builder"}}
```

- After `commit_transaction` the whole transaction undoes as one step.
- `abort_transaction` reverts everything the transaction did and forgets it, as if it never happened.
- Each author has at most one open transaction, so several agents can each have their own at once.

![A tower and posts built in one transaction (one batch and one update_entities); one undo removes both](images/editing_transaction.jpg)

*Built in one transaction on a flattened site (one `batch` of 18 spawns, then one `update_entities`). A single
`undo` removed all of it.*

## Rolling back one agent's work

`rollback_changes` reverts some changes out of order and keeps the rest:

```json
{"method": "rollback_changes", "params": {"author": "builder-2"}}
{"method": "rollback_changes", "params": {"workspace": "harbour"}}
{"method": "rollback_changes", "params": {"transaction": 7}}
{"method": "rollback_changes", "params": {"since_seq": 120}}
```

Filters combine (`{author, since_seq}`). If a later change by someone else touched the same thing (the same
entity id, terrain edit, script name or setting), nothing is reverted and the reply lists the **conflicts**:

```json
{"ok": false, "reverted": [], "conflicts": [{"key": "entity:1", "change": 1, "later": 2, "later_author": "agent"}]}
```

Then choose: `partial: true` reverts everything except the conflicting things, `force: true` reverts those too
(the later edits to them are lost). A rollback is itself a change, so `undo` takes it back.

## Workspaces

A workspace is a named branch of one agent's work, optionally owning an area of the world.

```json
{"method": "workspace_create", "params": {"name": "harbour", "region": {"x": 100, "z": 100, "radius": 30},
                                          "claim": true, "_agent": "alice"}}
```

- Changes by the owner are tagged with the workspace: pass `_workspace`, or leave it out and the author's newest
  open workspace is used.
- **Claims.** While a region is claimed, an edit by another author that reaches inside it (an entity there before
  or after the edit, or a terrain edit centred there) is refused and nothing changes:
  `refused: the edit reaches (100.0, 100.0), inside the region claimed by workspace 'harbour' (owner 'alice')`.
  Someone working for that workspace passes `_workspace: "harbour"`. Regions are `{x, z, radius}` or
  `{min: [x, z], max: [x, z]}` in the site frame; two claimed regions of different owners cannot overlap.
- `workspace_claim {name, region?}` claims (or moves the claim), `workspace_release {name}` frees the area.
- `workspace_list` shows every workspace with its changes (active, accepted, reverted), who made them, and its
  conflicts: things its changes touched that changes outside it touched later.
- `workspace_merge {name}` accepts the work: its changes are marked accepted (no longer rolled back with the
  workspace; undo can still take them back), the claim is released and the workspace is closed.
- `rollback_changes {workspace}` throws away one workspace's work.

Authors name themselves, so claims guard against accidents between cooperating agents; they are not security.

## A multi-agent session

1. A lead agent makes one workspace per worker: `workspace_create {name: "north-farms", owner: "farmer",
   region: {...}, claim: true}`.
2. Each worker passes its `_agent` name on every call and builds inside its region. Edits that stray into
   another worker's region fail with a clear message.
3. The lead watches `poll_events {types: ["changed"]}` and `workspace_list`.
4. Good work: `workspace_merge`. Bad work: `rollback_changes {workspace}`, resolving conflicts with `partial`.

## Memory and settings

The journal lives in memory and is not saved with scenes. It keeps at most 500 changes (undone ones included) and
about 256 MB; the oldest are dropped first (`history` shows `evicted`). `journal_config {max_changes, max_mb,
enabled, clear}` changes this. To find what changed, the journal keeps one extra copy of every entity in memory.

## Limits

- Not journaled: the camera and player, input, game UI widgets, sounds, particle emitters, vehicles, navigation
  data (`nav_add`), save files and files written by tools. `load_game` and `load_scene` are journaled for the parts
  above (entities, terrain, scripts, settings, star system, destruction); the player position is not put back, nor are roads, residents and navigation.
- Terrain edits have no ids: undo removes or adds back an edit with the same values, so overlapping identical
  edits are interchangeable, and an edit that comes back goes to the end of the list.
- Undoing changes to the star system rebuilds it (as `set_terrain` does), which can take a moment and puts the
  player on the home planet's frame.

## Tools

| Tool | What it does |
| --- | --- |
| `undo {steps?, author?, force?}` | Undo the last step(s). |
| `redo {steps?}` | Redo what undo took back. |
| `history {limit?, author?, workspace?, seq?}` | The journal, newest first, or one change in full. |
| `journal_config {enabled?, max_changes?, max_mb?, clear?}` | Journal limits; switch it off or clear it. |
| `begin_transaction {name}` | Start the calling author's transaction. |
| `commit_transaction` | Close it; it undoes as one step. |
| `abort_transaction {force?}` | Revert and forget it. |
| `rollback_changes {author?, workspace?, transaction?, since_seq?, force?, partial?}` | Revert some changes, keep the rest. |
| `workspace_create {name, owner?, region?, claim?, description?}` | Make a workspace. |
| `workspace_list {open_only?}` | Workspaces with their changes and conflicts. |
| `workspace_claim {name, region?, force?}` | Claim its region. |
| `workspace_release {name, force?}` | Release the claim. |
| `workspace_merge {name, force?}` | Accept its work and close it. |

For tool authors: a tool is journaled when its `edits` flag says so (`Tool::edits()` / `Tool::read_only()` in
`src/tools.rs`) or, when unset, by its name (`spawn_*`, `update_*`, `set_*` except camera/input/pause, `edit_*`,
`plan_*`, `clear_*`, `batch`, `command`... see `editor::mutates`). The code is in `src/editor/`.
