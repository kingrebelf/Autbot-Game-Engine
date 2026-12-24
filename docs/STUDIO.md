# Autbot Studio

Autbot Studio is the visual editor built into the engine window. Press **F1** while playing (or start with
`autbot studio`, `autbot --studio`, or type `studio` in the console). The engine's own renderer is the 3D view, so
you edit the real world in real time, with its lighting, weather and streaming. F1 again (or **Close**) goes back
to playing, and the camera returns to where the player was.

![Autbot Studio: the scene tree on the left, a selected crate with its move arrows, the inspector on the right](images/studio.jpg)

| | |
| --- | --- |
| ![Create: a town or village as a short form, and the Missions tab](images/studio_create.jpg) | ![Find anything: type a few letters, press Enter](images/studio_find.jpg) |
| ![New scene: empty world, flat ground, or one of the scenes that come with the engine](images/studio_new.jpg) | ![Any engine tool as a form, made from its own description](images/studio_tool.jpg) |

*Drawn by the Studio's own code with sample data (`preview_studio`, see below) over a picture made by the engine.
Captures from a real window: [selecting](images/studio_real_select.jpg), [validation](images/studio_real_validation.jpg),
[dragging](images/studio_real_gizmo_drag.jpg), from before the panels were redone in December 2026.*

**Every edit the Studio makes is an agent tool call.** Moving an entity, renaming it, painting terrain, dropping a
model: each goes through the same tool registry (`src/tools.rs`) by name, exactly as an AI agent would call it. So
edits are journaled for undo the same way, agents and people can work on one world at the same time, and anything
you can do in the Studio an agent can do too. The Studio also shows what agents do, as they do it.

## Making something in five minutes

1. **File, New scene** (Ctrl+N). Pick **Flat ground**.
2. Left panel, **Create**, **Town or village**. Say what you want in your own words ("a small walled medieval village
   in Germany"), press **Place in the view** and click where it should stand. A moment later it is there.
3. Not quite right? **Another version** makes a different one in the same place. **Remove** takes it away.
4. Select a building with the mouse, move it with the arrows, change it in the **Inspector**.
5. **Play here** drops you into it on foot. Esc comes back.
6. Ctrl+S saves it.

Everything can be undone, a whole town in one step.

## Layout

| Area | What it holds |
| --- | --- |
| Toolbar (top) | The File, Edit and View menus, Save, Undo, Redo, gizmo tool (Move, Rotate, Scale), World/Local axes, Snap, Grid, hold the world still, physics preview, **Play here**, the scene's name with a dot while it has unsaved changes, **Find anything**, Close |
| **Scene** (left) | The entities as a tree (children under their parent), a search box (name, mesh, tag or `#id`), Add, Duplicate, Delete. Drag a row onto another to make it the parent. Right-click a row for more. Double-click frames it. |
| **Create** (left, second tab) | The procedural tools as short forms: see below. |
| **Inspector** (right) | Every field of the selected entity: name, mesh, position, rotation, scale, colour, animation clip, physics, material, mass, light, tags, data (JSON) and the Rhai script, checked as you type. With several selected, a change goes to all of them and a move shifts them together. |
| **World** (right, second tab) | Time and weather, the terrain brush, snapping steps, camera speed. |
| **Settings** (right, third tab) | Every engine setting with a search box, sorted into what is saved with the scene and what belongs to this computer, and the quality presets. |
| Bottom tabs | **Assets** (drag one into the view), **Missions** (play one, check it for mistakes, or have the engine try every path, and the graph editor), **Console**, **History** (the change journal), **Validation** (problems found in the world; click one to go there). |
| View | The engine's picture with selection boxes, labels, the gizmo, a grid that follows the land, optional collider and bounding boxes, and the **top view** in the corner. |

The side and bottom panels can be dragged wider or narrower, and hidden from the View menu.

## Create

**Create** lists what the engine can make by rule: *Places* (town or village, city, building with rooms, road), *Life*
(residents, lanes and signals, traffic, a person, wanderers, a vehicle), *Nature* (scatter, fire, smoke and magic,
lights) and *World* (new landscape, reshape the land). Each opens a short form with the few choices that matter; a
choice left at **By the rules** is made by the engine to suit the place and time. **Make it** runs it at once. For
things that stand somewhere, **Place in the view** lets you click the spot (the ring shows how much land it needs), or
the start and the end of a road.

After a town or city, **Another version** plans it again with the next variation on the same spot. What stands is
listed under **In this world**, with **Go to** and **Remove**.

## Find anything

**Ctrl+K** opens one search box for everything: commands, things to create, objects in the scene, scenes, settings and
all the engine's tools. Type a few letters, use the arrow keys, press Enter. A tool that has no button of its own opens
as a form made from its description, so everything an agent can do can also be done by hand.

## Files

| | |
| --- | --- |
| New (Ctrl+N) | an empty world, flat ground, or a copy of a scene that comes with the engine |
| Open (Ctrl+O) | scenes in `scenes/`, or type a path |
| Save (Ctrl+S), Save as (Ctrl+Shift+S) | plain JSON. The player is saved where they stood, not at the editor camera |

Closing the window, opening another scene or starting a new one asks first when there are unsaved changes. While you
work a copy is kept in `saves/studio_recovery.json`; after a crash the Open dialog offers it.

## Camera and selection

| Input | Action |
| --- | --- |
| Right mouse button held | mouse look (the cursor is hidden and locked) |
| W A S D (with the right button) | fly forward, left, back, right |
| Q / E (with the right button) | down / up |
| Shift (with the right button) | four times faster |
| Mouse wheel | with the right button: camera speed; without: dolly forward and back |
| Left click | select the entity under the mouse (ray against its box); empty space clears |
| Ctrl or Shift + click | add to or remove from the selection |
| Left drag on empty space | box select (entities whose centre is inside) |
| Double click | frame the selection |
| F | frame the selection |
| Esc | cancel a gizmo drag, turn off the brush, or clear the selection |

## Gizmos

| Key | Tool |
| --- | --- |
| W | move: drag an axis arrow, or the centre dot to move in the plane facing you |
| E | rotate: drag a ring |
| R | scale: drag an axis handle, or the centre square to scale evenly |

**World / Local** switches the gizmo between the site's axes and the entity's own. **Snap** rounds moves, angles and
scales to the steps in the World tab (default 0.5 m, 15 degrees, 0.1). While you drag, the entity moves live; when
you let go the Studio puts it back and makes **one** real edit: `transform_entities {ids, translate}` for a plain
move when that tool exists, otherwise one `batch` of `update_entity` calls. So one drag is one undo step. With
several entities selected, the move applies to all; rotation and scale apply to each about its own origin.

## Keyboard

| Key | Action |
| --- | --- |
| F1 | open / close the Studio |
| Ctrl+Z | undo |
| Ctrl+Y, Ctrl+Shift+Z | redo |
| Ctrl+D | duplicate the selection |
| Ctrl+C, Ctrl+V | copy, and paste at the mouse |
| Ctrl+A | select everything near the camera |
| Ctrl+N, Ctrl+O, Ctrl+S, Ctrl+Shift+S | new, open, save, save as |
| Ctrl+K | find anything |
| End | set the selection down on the ground |
| Delete | delete the selection (children go with their parent) |
| G | grid on / off |

Shortcuts are ignored while you type in a text field.

## Play in the editor

**Play here** hides the panels and hands control to the player, standing on the ground under the editor camera, with
the simulation running. Esc (or F1) comes back to the editor camera, with the simulation paused again if it was.

The pause button holds or releases the whole simulation (scripts, physics, the clock) with `set_paused`.
**Physics preview** runs the rigid bodies (dynamic entities) and, when you turn it off, puts every one of them
back where it was, so you can try a stack of crates and undo the experiment.

## Terrain brush

In the World tab pick **raise**, **lower**, **flatten** or **clear** (vegetation), a radius and a height, then click
or drag in the view. A ring lying on the land shows what it will touch. Each click is one `edit_terrain` call, a drag
adds one each half radius, and a whole stroke is one undo step. Esc puts the brush away.

## Assets

The Assets tab lists the primitives, two trees, and models: the results of `search_assets` (the asset manager)
with thumbnails from `asset_thumbnail`, or, in a build without them, the `.gltf` and `.glb` files under the working
folder (filtered by the search box). Drag one into the view: it is placed with `place_on_surface` when that tool
exists, otherwise at the point under the mouse with `snap_to_ground`.

## Two views

The top view (toggle **Top view**) is a second, orthographic view from above, centred on the camera: every
entity's footprint, the selection highlighted, the camera and its field of view. Click to select, double-click to
fly there, wheel to zoom. It is drawn from the entity boxes, not rendered by the GPU; a second rendered 3D view
(a picture-in-picture camera) needs the renderer to draw two views a frame and is a follow-up.

## Agents and the Studio

Three tools let agents drive and read the editor:

- `studio {open?, play?, select?, frame?, gizmo?, space?, snap?, snap_move?, snap_angle?, grid?, colliders?, bounds?,
  top_view?, physics_preview?, panels?, camera_speed?, open_scene?, save_scene?}` opens or closes it, changes what it shows,
  and opens and saves scene files.
- `studio_state` reports whether it is open (and in a window), play-in-editor, the selection, gizmo and snap
  settings, panels, overlays, the scene file, unsaved changes and the editor camera.
- `studio_ui {click?, text?, key?, drag_to?, wheel?, picture?, widgets?}` uses the panels themselves without a window or a
  mouse: `click` takes a label as shown ("Create", "Town or village") or `[x, y]`. `picture` saves what a person would
  see (`world: false` leaves the world out, which is much faster), `widgets` lists what is on screen.

Examples:

    autbot call studio "{\"open\": true, \"select\": [12], \"frame\": true}"
    autbot call studio "{\"gizmo\": \"rotate\", \"colliders\": true}"
    autbot call studio_state
    autbot call studio_ui "{\"click\": \"Create\", \"picture\": \"studio.png\"}"

The Studio state lives in the engine, so the tools work in a headless engine too (`window: false`); the panels show
only in a game window. The Studio refreshes its scene tree several times a second and reads the selected entity
every frame, so changes made by agents and scripts appear at once. When the engine has the shared selection tools
(`select`, `get_selection`) the Studio's selection is the engine's: an agent selecting entities selects them in
the editor. The Studio emits the event `studio {open, play?}`, and `selection_changed` when the engine has no
selection tool of its own.

## Tools the Studio builds on

The Studio calls these by name and works without the ones a build lacks:

| Tool | Without it |
| --- | --- |
| `undo`, `redo`, `history` (editor core) | the Studio keeps its own undo history of the edits it made (200 steps) |
| `hierarchy`, `set_parent` | a flat entity list; no re-parenting |
| `select`, `get_selection` | the selection is the Studio's own |
| `transform_entities` | gizmo edits commit as `batch` + `update_entity` |
| `duplicate_entities` | copies are made with `spawn_entity` (and `set_light`) |
| `place_on_surface` | drops land on the ground under the mouse with `snap_to_ground` |
| `validate_world`, `fix_world` | the Validation tab is empty |
| `search_assets`, `asset_thumbnail` | glTF files under the working folder, drawn icons |

Always used: `get_entity`, `update_entity`, `spawn_entity`, `delete_entities`, `set_light`, `batch`, `raycast`,
`edit_terrain`, `undo_terrain`, `set_settings`, `set_paused`, `lint_script` and console commands.

## How it is built

- `src/studio/math.rs`: the camera's rays and projection, ray-box picking, box select, gizmo drags, snapping.
- `src/studio/tree.rs`: the scene tree (folding, search, loop-safe), cycle checks for re-parenting.
- `src/studio/inspector.rs`: entity JSON to editable fields and back to `update_entity` / `set_light` parameters.
- `src/studio/gui.rs`: the view, tree, inspector and overlays, a pure function of a `View` that returns `Action`s.
- `src/studio/panels.rs`: the menus, Create, missions, settings, dialogs and Find anything.
- `src/studio/recipes.rs`: what Create offers, as data. Add an entry here to give a tool a place in it.
- `src/studio/forms.rs`: a form for any tool, from its parameter list.
- `src/studio/files.rs`: new, open, save, unsaved changes and the recovery copy.
- `src/studio/chrome.rs`: colours, fonts, icons and the small widgets everything else is made of.
- `src/studio/remote.rs`: the panels without a window (`studio_ui`).
- `src/studio/host.rs`: [egui](https://github.com/emilk/egui) on the window (`egui-winit` in, `egui-wgpu` out).
- `src/studio/mod.rs`: the state on the engine, the `studio` tools, gathering the `View`, carrying out `Action`s.

The panels use egui 0.38 (pure Rust, builds on Windows, Linux and macOS, made for wgpu 30 and winit 0.30). Gizmos
are the Studio's own (`transform-gizmo-egui` needs an older egui). Overlays are drawn in 2D over the frame, so
boxes and the grid show through objects in front of them.

To draw the preview pictures again (Linux, software Vulkan), with sample data in the panels:

    VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json AUTBOT_STUDIO_PREVIEW=/tmp/studio.png \
      cargo test --release --bin autbot preview_studio -- --ignored

`AUTBOT_STUDIO_BG` picks the background picture.

## Limits and follow-ups

- The 3D view is the full window under the panels; the camera is not shifted to the free area between them.
- The second view is a 2D top-down map, not a second rendered camera.
- Overlays are not depth tested.
- Entities on other bodies than the one in view are listed but not drawn or pickable.
- glTF models not yet loaded by the renderer are boxed as 1 m cubes until they are.
- The tree lists what is loaded; objects unloaded far from the camera appear as you get near them.
