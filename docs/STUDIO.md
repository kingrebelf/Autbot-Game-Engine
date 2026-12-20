# Autbot Studio

Autbot Studio is the visual editor built into the engine window. Press **F1** while playing (or start with
`autbot studio`, `autbot --studio`, or type `studio` in the console). The engine's own renderer is the 3D view, so
you edit the real world in real time, with its lighting, weather and streaming. F1 again (or **Close**) goes back
to playing, and the camera returns to where the player was.

![Autbot Studio, real screenshot: a table selected, the move gizmo, scene tree, inspector, top view and assets](images/studio_real_select.jpg)

![The Validation tab after "Validate around camera": one floating cube](images/studio_real_validation.jpg)

![Dragging the move gizmo along X: the arrow turns yellow and the child cup follows the table](images/studio_real_gizmo_drag.jpg)

*Real captures of the engine window at 1920x1080 on an RTX 4090 (Windows 11, Vulkan), main at 3acd6ec, 40-45 fps
with the Studio open. The older preview picture rendered by `preview_studio` (see below), with sample data in the
panels, is still at [images/studio.png](images/studio.png).*

### Smoke test of this build (2026-12-20)

Run over the agent API (`POST /rpc`) against the window above:

| Check | Result |
| --- | --- |
| `describe_engine` | 229 tools in 31 categories |
| `place_on_surface` a cup `on` the table | rests on the table top, 9 of 9 contact points |
| `validate_world` | floating cube flagged (`floating`, 1.59-2.68 m); the table was also flagged `tilted` and `unsupported` while it stood on a 25 degree slope, and passed once the ground was flattened |
| `undo` / `redo` | the last spawn removed and restored (3 -> 2 -> 3 entities); a gizmo drag undone back to its start |
| `set_parent` + `hierarchy` | cup under table; the cup follows when the table is dragged |
| Studio from the API | `studio {open, select, frame}`, `top_view`, `bounds` all applied |
| Mouse | Validation tab, "Validate around camera" and the X arrow drag work with a real mouse |

**Every edit the Studio makes is an agent tool call.** Moving an entity, renaming it, painting terrain, dropping a
model: each goes through the same tool registry (`src/tools.rs`) by name, exactly as an AI agent would call it. So
edits are journaled for undo the same way, agents and people can work on one world at the same time, and anything
you can do in the Studio an agent can do too. The Studio also shows what agents do, as they do it.

## Layout

| Area | What it holds |
| --- | --- |
| Toolbar (top) | Undo, Redo, gizmo tool (Move, Rotate, Scale), World/Local axes, Snap, overlays (Grid, Colliders, Bounds, Top view), Pause sim, Physics preview, **Play**, Close |
| Scene (left) | The entities as a tree (children under their parent), a search box (name, mesh, tag or `#id`), quick spawn buttons, duplicate, delete, unparent. Drag a row onto another to make it the parent. Right-click a row: rename, frame, duplicate, delete, unparent. Double-click frames it. |
| Inspector (right) | Every field of the selected entity: name, mesh, position, rotation, scale, snap to ground, colour, emissive, animation clip, collider, dynamic, upright, material, mass, density, light (colour, brightness, range, spot cone, flicker, on), tags, data (JSON) and the Rhai script, linted as you type (`lint_script`). A field is applied when you let go of it (end of drag, Enter, or clicking elsewhere). |
| World (right, second tab) | Time of day, time rate, clouds, rain, snow, fog and wind sliders (`set_settings`); the terrain brush; snapping steps; camera speed; and which of the engine tools the Studio builds on are present in this build. |
| Bottom tabs | **Assets** (primitives, trees and models: drag one into the view), **Console** (the engine console and its log), **History** (the change journal), **Validation** (`validate_world` issues; click one to go there). |
| View | The engine's picture with selection boxes, labels, the gizmo, the grid and optional collider and bounding boxes, plus the **top view** in the corner. |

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
| Ctrl+A | select everything near the camera |
| Delete | delete the selection (children go with their parent) |
| G | grid on / off |

Shortcuts are ignored while you type in a text field.

## Play in the editor

**Play** hides the panels and hands control to the player, standing on the ground under the editor camera, with
the simulation running. Esc (or F1) comes back to the editor camera, with the simulation paused again if it was.

**Pause sim** pauses or resumes the whole simulation (scripts, physics, the clock) with `set_paused`.
**Physics preview** runs the rigid bodies (dynamic entities) and, when you turn it off, puts every one of them
back where it was, so you can try a stack of crates and undo the experiment.

## Terrain brush

In the World tab pick **raise**, **lower**, **flatten** or **clear** (vegetation), a radius and a height, then click
or drag in the view. Each click is one `edit_terrain` call at the point under the mouse (`raycast`); a drag adds one
edit each half radius. The engine keeps at most 128 terrain edits (the tab shows how many are used); **Undo last
terrain edit** calls `undo_terrain`.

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

Two tools let agents drive and read the editor:

- `studio {open?, play?, select?, frame?, gizmo?, space?, snap?, snap_move?, snap_angle?, grid?, colliders?, bounds?,
  top_view?, physics_preview?, panels?, camera_speed?}` opens or closes it and changes what it shows.
- `studio_state` reports whether it is open (and in a window), play-in-editor, the selection, gizmo and snap
  settings, panels, overlays and the editor camera.

Examples:

    autbot call studio "{\"open\": true, \"select\": [12], \"frame\": true}"
    autbot call studio "{\"gizmo\": \"rotate\", \"colliders\": true}"
    autbot call studio_state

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
- `src/studio/gui.rs`: the panels and overlays, a pure function of a `View` that returns `Action`s.
- `src/studio/host.rs`: [egui](https://github.com/emilk/egui) on the window (`egui-winit` in, `egui-wgpu` out).
- `src/studio/mod.rs`: the state on the engine, the `studio` tools, gathering the `View`, carrying out `Action`s.

The panels use egui 0.38 (pure Rust, builds on Windows, Linux and macOS, made for wgpu 30 and winit 0.30). Gizmos
are the Studio's own (`transform-gizmo-egui` needs an older egui). Overlays are drawn in 2D over the frame, so
boxes and the grid show through objects in front of them.

To render the preview picture (`images/studio.png`) again (Linux, software Vulkan):

    VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json AUTBOT_STUDIO_PREVIEW=docs/images/studio.png \
      cargo test --release --bin autbot preview_studio -- --ignored

`AUTBOT_STUDIO_BG` picks the background picture (default `docs/images/village.jpg`).

## Limits and follow-ups

- The 3D view is the full window under the panels; the camera is not shifted to the free area between them.
- The second view is a 2D top-down map, not a second rendered camera.
- Overlays are not depth tested.
- Entities on other bodies than the one in view are listed but not drawn or pickable.
- glTF models not yet loaded by the renderer are boxed as 1 m cubes until they are.
- Seen in the 2026-12-20 real-window test: `validate_world` called over the API does not fill the Validation tab
  (only its own "Validate around camera" button does); the issue count toast reads "1 issues"; the inspector's
  position fields show the old value until a gizmo drag is let go; with the stats HUD on (F3) its text is drawn
  under the Scene panel and across the view, so turn it off for screenshots.
