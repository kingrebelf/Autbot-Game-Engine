# Animation graphs

An animation graph decides what pose a glTF model has every frame: blend spaces that mix idle, walk and
run by speed, state machines that move between locomotion, jumping and dying, layers that wave an arm
over whatever the legs are doing, additive poses, root motion that moves the entity with the clip, and
named events at clip times (footsteps). A graph is plain JSON: agents and scripts author it without
recompiling, and it is saved with the entity in scenes and save games.

An entity with a graph (`anim_graph`) is driven by it; its `animation` clip field is ignored until the
graph is removed. Entities without one play their clip exactly as before ([ANIMATION.md](ANIMATION.md)).

![Three foxes driven by one graph: speed 0 (Survey), speed 2 (half walk, half run, in step) and speed 3 (run)](images/anim_graph_fox.jpg)

*One graph on three foxes (Khronos sample model): `speed` 0 plays Survey, 2 blends Walk and Run half and half with
their feet in step, 3 runs.*

## Agents

```
define_anim_graph {name: "hero", graph: {...}, mesh: "models/hero.glb"}   # check it (and against a model) and keep it
set_anim_graph    {id: 7, graph: "hero", params: {speed: 0}}              # or graph: {...} inline; null removes it
set_anim_param    {id: 7, name: "speed", value: 3.2}
set_anim_param    {id: 7, params: {speed: 1.4, grounded: true, jump: true}}   # several at once; a trigger is true
anim_graph_state  {id: 7}     # {state, params, layers: [...], root_motion, events}
```

The same can be done with entity fields: `anim_graph` (a graph object, or a `define_anim_graph` name) and
`anim_params` (`{name: value}`) on `spawn_entity`, `update_entity`, `update_entities` or in a scene file. A
name is replaced by the graph itself the first time it is used, so a saved scene stands alone. Every error
says where in the JSON it is, with a "did you mean" for misspelled node types, keys, states, parameters,
clips and bones:

    graph.layers[1].mask: unknown bone 'spine01' (did you mean 'spine_01'?); known: root, pelvis, ...
    graph.node.transitions[2].to: unknown state 'jmup' (did you mean 'jump'?); known: jump, locomotion

`anim_graph_state` shows each layer's machines (the states being blended with their weights and normalised
times, and the transition in progress), each blend space's child weights and clip times, the parameters,
the root motion of the last frame and the events it raised. Events go to agents as `anim_event
{id, name, clip, layer}` (`poll_events`).

## Scripts

    set_anim_param(id, "speed", 2.5)      numbers or true/false
    anim_trigger(id, "jump")              set a trigger; the transition that uses it clears it
    get_anim_param(id, "speed")           the value, or () when it was never set
    anim_state(id)                        "locomotion", or "air/fall" in a nested machine
    anim_events(id)                       events of the last frame, e.g. ["foot_l"]
    anim_root_motion(id)                  [dx, dy, dz, yaw_deg] of the last frame, site frame

A character that runs with the player's speed and jumps:

    fn update(dt) {
        let v = get_velocity(ID);
        set_anim_param(ID, "speed", sqrt(v[0] * v[0] + v[2] * v[2]));
        if action_down("jump") { anim_trigger(ID, "jump"); }
        for e in anim_events(ID) { if e == "foot_l" || e == "foot_r" { play_sound_at("footstep", get_pos(ID)[0], get_pos(ID)[1], get_pos(ID)[2]); } }
    }

## A worked example

Idle, walk and run blended by speed, a jump state, and an upper-body wave layer turned on by a parameter.
The clip and bone names are a typical humanoid's; use `list_animations` for yours, and node names from the
model (Blender bone names are kept).

```json
{
  "params": {"speed": 0, "grounded": true, "jump": "trigger", "wave": 0},
  "root_motion": {"node": "root", "mode": "in_place"},
  "events": {
    "Walk": [{"name": "foot_l", "time": 0.05}, {"name": "foot_r", "time": 0.55}],
    "Run":  {"foot_l": 0.02, "foot_r": 0.36}
  },
  "layers": [
    {"name": "base", "node": {
      "type": "machine",
      "start": "locomotion",
      "states": {
        "locomotion": {"type": "blend1d", "param": "speed", "children": [
          {"at": 0,   "node": "Idle"},
          {"at": 1.4, "node": "Walk"},
          {"at": 4,   "node": "Run"}
        ]},
        "jump": {"type": "clip", "clip": "Jump", "loop": false},
        "fall": "Fall"
      },
      "transitions": [
        {"from": "locomotion", "to": "jump", "when": ["jump", "grounded"], "duration": 0.1},
        {"from": "jump", "to": "fall", "exit_time": 0.95, "duration": 0.2},
        {"from": "fall", "to": "locomotion", "when": "grounded", "duration": 0.15, "curve": "ease_out"},
        {"from": "*", "to": "fall", "when": "!grounded", "duration": 0.3, "priority": -1}
      ]
    }},
    {"name": "wave", "node": "Wave", "weight": "wave",
     "mask": {"include": ["spine_01"], "exclude": ["thigh_l", "thigh_r"]}}
  ]
}
```

`set_anim_param {id, params: {speed: 2.7}}` blends walk and run half and half with their feet in step;
`{jump: true}` jumps (only when `grounded`), and the machine falls and lands by itself; `{wave: 1}` waves
the upper body from `spine_01` up while the legs keep walking.

## Schema

A graph is an object with:

| key | what |
|---|---|
| `params` | `{name: default}`. A number makes a float parameter, `true`/`false` a bool, `"trigger"` a trigger (a bool that a transition clears when it fires). Every parameter a node uses must be declared. |
| `node` | One node: the whole pose. Or instead: |
| `layers` | `[{name, node, weight?, mask?, mode?, reference?}]`, bottom first. The first layer is the base pose; each later one is put over the result with its `weight` (a number 0-1 or a float parameter's name), only on the bones of its `mask`, and `mode` `"override"` (default: blend towards it) or `"additive"` (add its difference from `reference`). |
| `root_motion` | `true` (= `"apply"`), `"apply"`, `"in_place"` or `{node, mode, yaw}`. See below. |
| `events` | `{clip: [{name, time}]}` or `{clip: {name: seconds or [seconds...]}}`: events of every node that plays that clip. |

**Nodes.** A string is a looping clip. Otherwise an object with a `type`:

| type | keys |
|---|---|
| `clip` | `clip` (name), `speed` (number, or a float parameter; negative plays backwards; default 1), `loop` (default true; a clip that does not loop holds its last frame), `events` (as above, for this node only). |
| `blend1d` | `param` (a float parameter), `children: [{at, node}]` (where on the parameter each child plays alone; between two neighbours the weight is shared linearly), `sync` (default true). |
| `blend2d` | `x`, `y` (float parameters), `children: [{at: [x, y], node}]`, `mode`: `"cartesian"` (default) or `"directional"` (speed and angle: for sets of strafes on rings around an idle in the centre), `sync` (default true). Weights are gradient bands (freeform). |
| `blend` | `base`, `top` (nodes), `weight`, `mask`, `mode`, `reference`: one layer inside a tree. |
| `machine` | `states: {name: node}`, `start` (needed with several states), `transitions: [...]`. States may hold any node, including another machine. |

**Sync.** With `sync` (the default) the children of a blend space share one phase: the space runs at the
weighted length of its children, and each child is at the same fraction of its own clip, so walk (1 s) and
run (0.7 s) blended half and half both run a 0.85 s pass and their feet land together. `sync: false` lets
every child keep its own clock. A transition with `match_phase: true` starts its target at the phase the
source state was at (walk to run in step).

**Transitions.**

| key | what |
|---|---|
| `from`, `to` | State names. `from: "*"` (or `"any"`) is any state; it does not restart the state it leads to unless `self: true`. |
| `when` | One condition or a list (all must hold). As text: `"speed > 0.5"` (`<`, `<=`, `>`, `>=`, `==`, `!=`), `"grounded"`, `"!grounded"`, `"jump"` (a trigger), or as `{param, op, value}`. |
| `exit_time` | The source state's normalised time it must have reached: 1 is the end of its first pass (2 the end of the second); a clip that does not loop stops at 1. Alone it makes an automatic transition. A transition needs `when` or `exit_time`. |
| `duration` | Cross-fade seconds (default 0.2; 0 cuts). |
| `curve` | `smooth` (default), `linear`, `ease_in`, `ease_out`. |
| `priority` | Higher is tried first (default 0); then any-state transitions, then the order written. One transition fires per machine per frame; a new one may interrupt a cross-fade. |
| `match_phase` | Start the target at the source's phase. |

**Masks.** `"spine_01"` (that bone and everything below it), `["spine_01", "neck"]`, or
`{include: [...], exclude: [...]}` (an empty include means every bone).

**Additive.** `mode: "additive"` adds the layer's difference from its `reference` pose, times the weight,
to the pose below (rotations multiply, translations add, scales multiply). `reference` is a clip name (its
first frame) or `{clip, time}`; without one the first frame of the layer's own first clip is used. A lean
or breathing clip made against a neutral pose works on top of any locomotion.

## Root motion

With `root_motion` the root bone's horizontal movement and its turn about the vertical (yaw) are taken out
of the pose every frame, so the model stays on the entity's origin, and measured instead. `node` names the
root (default: the highest node that a clip translates); `yaw: false` leaves turning in the pose.

- `"apply"` (or `true`): the engine moves the entity by it: the clip's distance times the entity's scale,
  turned by its yaw, added to `position` x and z, and the turn added to its yaw. Height follows the ground
  as before when `snap_to_ground` is on; vertical motion stays in the pose (a jump rises visibly). Dynamic
  (physics) entities are not moved.
- `"in_place"`: the same, but the entity is not moved. Controllers and NPC code read the motion with
  `anim_root_motion(id)` or `anim_graph_state` (`root_motion.delta` in model space, `yaw_deg`) and move the
  entity themselves.

Blended clips give the blended motion; with sync a 50/50 walk and run covers half of each clip's distance
per shared pass. Motion is counted correctly across loop wraps. Only the base layer gives root motion.
NPCs that walk by navigation (`npc_goto`...) are already moved by the engine: give them `in_place` (or no
root motion) and drive `speed` from their velocity.

## Events

Events are named times in clips (`foot_l` at 0.32 s). An event fires when the clip's playhead passes its
time, in the direction of play, once per pass and also when the pass wraps between two frames; an event at
time 0 fires when the clip starts. Under blending only the **clip with the largest share of its layer**
fires events that frame, so a cross-fade or a blend space never doubles footsteps (in a synced blend space
the steps of the heavier clip are heard). Each layer has its own dominant clip.

They reach agents as `anim_event {id, name, clip, layer}` and scripts through `anim_events(id)`, which lists
the names of the last frame.

## Saving

`anim_graph` and `anim_params` are entity fields, so `save_scene`, `load_scene` and save games keep them.
The graph's running state (which state, clip times) is not saved: after a load the graph starts in its
`start` state with the saved parameters and moves to where they lead within its transitions.

## Limits

- At most 1024 nodes and 16 levels of nesting per graph, 16 layers, 256 parameters, 4 states blending at
  once in one machine.
- Every clip node of the graph is evaluated each frame (zero-weight ones too, to keep their clocks), on the
  CPU, so very large graphs on many entities cost time; `perf` shows it under `sim animation`. Skinning the
  resulting pose runs on the GPU and follows the animation level of detail (docs/ANIMATION.md).
- Root motion comes from the base layer only; additive and override layers do not move the entity.
- Inverse kinematics run after the graph, on its pose (see the IK documentation when present).
