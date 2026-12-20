# Scene editing: hierarchy, selection, transforms, prefabs, hot reload

Autbot Studio and AI agents edit the world with the same tools. Everything on this page is a tool in the
registry (category `editor`), callable over MCP, HTTP (`POST /rpc`) and `autbot call`. The code is in
`src/sceneedit/`.

![Five instances of one prefab, each turned and scaled differently](images/scene_editing_prefabs.jpg)

*One `street_lamp` prefab (plinth > column > arm > lamp, four levels of parent and child) made with
`create_prefab` and placed five times with `spawn_prefab {rotation, scale, snap_to_ground: true}`.*

## Tools at a glance

| Tool | What it does | Changes the world |
| --- | --- | --- |
| `hierarchy {root?, depth?, filter?, limit?}` | The entity tree: id, name, mesh, tags, children | no |
| `set_parent {ids, parent, keep_world?}` | Make entities children of another (0 = none) | yes |
| `select {ids? \| filter? \| add? \| remove? \| clear? \| children?}` | Set the shared editor selection | selection only |
| `get_selection` | Selected ids, combined bounds, pivot | no |
| `transform_entities {ids?, translate?, rotate?, scale?, pivot?, space?, snap?}` | What a move/rotate/scale gizmo does | yes |
| `duplicate_entities {ids?, offset?, select?}` | Copy entities with everything below them | yes |
| `create_prefab {name, ids?, path?, overwrite?}` | Save entities to `prefabs/<name>.json` | writes a file |
| `spawn_prefab {name \| path, position?, rotation?, scale?, snap_to_ground?, select?}` | Place a copy of a prefab | yes |
| `list_prefabs {dir?}` | Prefab files and how many instances each has | no |
| `update_prefab {name \| path, from?}` | Push a prefab to all its instances (optionally saving an edited instance first) | yes |
| `hot_reload {enabled?, paths?, scene?, now?, force?}` | Reload changed models, scripts, prefabs and scenes | yes |

`delete_entity` and `delete_entities` also take `children: "reparent" | "delete"`.

Events (read with `poll_events`): `selection_changed {ids, count}`, `parent_changed {changes: [{id, parent}],
reason}`, `hot_reloaded {reloaded: [{kind, path, ...}]}`.

## Hierarchy

Every entity has a `parent` field (the id of its parent, 0 for none; it is left out of scene files when 0, so
old scenes load unchanged).

**Positions stay world values.** `position`, `rotation` and `scale` of a child are still where it is in the
world (the site frame of its body), so the renderer, physics, scripts and every other tool work as before. The
engine keeps each child's offset from its parent and, once a frame and after every editor tool:

- when a **parent moves** (by `transform_entities`, `update_entity`, `update_entities`, a script's `set_pos`,
  physics, anything), its children are put back at the same offset from it: they move, turn and scale with it;
- when a **child moves** by itself, its new place becomes its offset;
- parents are handled before children, so a chain of any depth follows in the same frame.

Notes:
- A `set_parent` that would make a loop (an entity under its own descendant) is refused. A loop in a
  hand-written scene file is cut when it loads.
- Parent and child must be on the same body.
- `set_parent {keep_world: false}` reads the children's current transform as an offset from the parent instead
  of keeping them where they are.
- **Deleting a parent:** by default its children go to its own parent (or become top-level) and stay where they
  are. `delete_entity {id, children: "delete"}` deletes the whole subtree. The same goes for an entity removed
  any other way (a script's `despawn`, the console): its children are handed to the grandparent.
- A parent scaled unevenly (for example `[1, 4, 1]`) with a turned child would need shear, which an entity cannot
  store; the child keeps its own scale axes in that case.
- Within one `batch`, a child is updated right after editor tools; after `update_entity` on the parent it
  follows at the end of the frame.

`hierarchy` is compact for big worlds: `depth: 1` lists only top-level entities with a `descendants` count,
`root` starts at one entity, `filter` keeps entities whose name, mesh or tag contains the text (with their
ancestors, so you see where they are), and `limit` (default 2000 nodes) caps the answer.

```json
{"method": "hierarchy", "params": {"filter": "lamp", "depth": 3}}
→ {"total": 28, "parented": 18, "returned": 4, "truncated": false,
   "tree": [{"id": 13, "name": "plinth_13", "mesh": "cube", "tags": ["prefab:street_lamp"],
             "children": [{"id": 14, "name": "column_14", "mesh": "cylinder", "descendants": 2}]}]}
```

## Selection

The selection is engine state shared by the Studio UI and every agent, so one can select and the other act on
it. Tools that take `ids` (`transform_entities`, `duplicate_entities`, `create_prefab`) use the selection when
`ids` is left out.

- `select {ids: [4, 5]}` or `select {filter: {tag: "house", near: [0, 0, 0], radius: 50}}` replaces it (the
  filter is the one `query_entities` takes).
- `select {add: [6]}`, `select {remove: [4]}`, `select {clear: true}`; `children: true` adds every descendant.
- `get_selection` returns `ids` (the last is the `active` one), `bounds` (each entity's unit box through its
  transform; primitives are 1 m across, so this is exact for them and approximate for models), and `pivot`, the
  centre that `transform_entities` turns and scales around by default.

Deleted entities drop out of the selection by themselves (with a `selection_changed` event).

## Transforming like a gizmo

```json
{"method": "transform_entities", "params": {"translate": [0, 0, 5], "rotate": [90, 0, 0], "scale": 1.5,
  "pivot": "center", "space": "world", "snap": {"move": 0.5, "angle": 15}}}
```

- `translate` is metres, `rotate` is `[yaw, pitch, roll]` degrees (the engine's Euler convention), `scale` is a
  factor (a number or `[x, y, z]`, between 0.0001 and 10000).
- `pivot`: `"center"` (default: the centre of the box around the entities' positions), `"each"` (every entity
  around its own origin) or a point `[x, y, z]`. Scaling also spreads entities out from the pivot.
- `space: "local"` moves and turns along each entity's own axes (local `-Z` is forward).
- `snap` rounds the requested deltas to steps (`move` metres, `angle` degrees, `scale` step). With
  `snap.absolute: true` the resulting positions, angles and scales are rounded to the grid instead.
- Only the top-most entities of the set are transformed; their children follow through the hierarchy (and are
  counted in `children_moved`).

`duplicate_entities {offset: [0, 0, 10]}` copies the selection with everything under it: copies of children
point at the copies of their parents, a copied root stays a sibling of its original, names get ` copy`, and the
copies become the selection (`select: false` keeps it).

## Prefabs

`create_prefab {name: "street_lamp", ids: [12]}` writes `prefabs/street_lamp.json`: the entity, its descendants,
scripts, data, lights, materials and physics settings, with positions relative to the root's position. With
several roots the first becomes the root and the others its children. `path` writes elsewhere (`.json`).

```json
{"autbot_prefab": 1, "name": "street_lamp", "pivot": [10, 196.6, -25],
 "entities": [
   {"id": 1, "name": "plinth", "mesh": "cube", "position": [0, 0.25, 0], "scale": [2, 0.5, 2], ...},
   {"id": 2, "parent": 1, "name": "column", "mesh": "cylinder", "position": [0, 2, 0], ...}]}
```

In the file, `id` is a node number (the root is 1) and `parent` refers to node numbers. You can write prefab
files by hand.

`spawn_prefab {name: "street_lamp", position: [x, 0, z], rotation: [45, 0, 0], scale: 0.8, snap_to_ground: true}`
places one: the root goes to `position` (with `snap_to_ground`, `position[1]` is the height above the terrain),
and the whole group is turned and scaled around it. Without `position` it lands on the ground in front of the
player. Every spawned entity gets the tag `prefab:<name>` and `data.prefab = {name, path, node, instance}`
(`instance` is the root's id).

**Updating instances.** `update_prefab {name}` pushes the prefab file to every instance in the world;
`update_prefab {name, from: <root id>}` first saves that edited instance back into the file. For each field the
engine compares the instance with what the prefab said before: fields an instance changed itself (a lamp painted
red, a child moved by hand) are **overrides** and are kept; the rest take the new values. Nodes added to the
prefab are added to every instance; nodes taken out are deleted. Each instance stays where it was placed. The
"before" is what the engine last spawned or pushed in this session; after a restart, every field except the
placement takes the file's value.

## Hot reload

On by default. About once a second the engine looks at the modification time and size of the files the world
uses (a few `stat` calls; no extra thread) and reloads what changed:

| File | What happens |
| --- | --- |
| a `.gltf` / `.glb` used as an entity's `mesh`, and the `.bin` buffers and images a `.gltf` refers to | the model is loaded again; every entity using it (animated ones too) shows the new mesh |
| a `.rhai` file named by an entity's `data.script_file` | the file becomes the entity's `script`, and `init()` runs again |
| a prefab file that instances in the world came from | pushed to the instances, as `update_prefab` does |
| the scene given with `hot_reload {scene: "scenes/x.json"}` | loaded again (skipped if the file is exactly what this engine saved) |
| `hot_reload {paths: [...]}` | watched too, handled by their extension |

Each reload prints `hot reload: <kind> <path>` to the console and raises `hot_reloaded`. `hot_reload {}` reports
the watched files and the last reloads; `now: true` checks at once; `force: true` reloads everything watched (or
just the given `paths`); `enabled: false` turns it off.

Scripts are kept inside entities, so a script file is linked by data:

```json
{"method": "spawn_entity", "params": {"mesh": "cube", "data": {"script_file": "scripts/door.rhai"}}}
```

## For Studio and tool authors

- Changing tools: `set_parent`, `select` (selection only), `transform_entities`, `duplicate_entities`,
  `create_prefab` (a file), `spawn_prefab`, `update_prefab`, `hot_reload` (when it reloads). Read-only:
  `hierarchy`, `get_selection`, `list_prefabs`.
- The selection lives in `Engine::sceneedit.selection`; the per-frame step is `sceneedit::tick` (called from
  `agent::tick`).
- The hierarchy's offsets are not saved; they are rebuilt from the world positions when a scene loads.
