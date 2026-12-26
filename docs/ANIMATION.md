# Animation

Entities whose mesh is a glTF model (`.gltf` or `.glb`) play the model's animation clips: skeletons
(skinned meshes, up to four bones per vertex) and parts that move on their own nodes (a propeller, a door).
Changing clip blends from the old pose over a quarter of a second.

For more than one clip at a time (state machines, blend spaces by speed or direction, upper-body layers,
additive poses, root motion and footstep events) give the entity an animation graph: see
[ANIMATION_GRAPHS.md](ANIMATION_GRAPHS.md). A plain `animation` clip, as below, is the simplest case and keeps
working unchanged.

## Agents

```
spawn_entity    {mesh: "models/Fox.glb", position: [10, 0, 5], snap_to_ground: true, scale: [0.02, 0.02, 0.02]}
list_animations {id: 1}                      # or {mesh: "models/Fox.glb"}: [{name: "Walk", seconds: 0.71}, ...]
play_animation  {id: 1, clip: "Run", speed: 1.2}
play_animation  {id: 1, clip: "Survey", once: true}   # holds the last pose, raises animation_finished
play_animation  {id: 1, clip: ""}            # back to the rest pose
animation_state {id: 1}                      # {clip, time, seconds, finished, blending}
list_animations {id: 1}                      # name, seconds, and for generated people the ground speed of each clip
```

The same three fields can be set directly: `animation` (clip name), `animation_speed` (1 as authored,
negative backwards) and `animation_once`, with `spawn_entity`, `update_entity`, `update_entities` or in a
scene file, so a scene or save remembers what each model was doing. A clip name that the model does not have is
refused by `play_animation` with a "did you mean", and printed to the console when set any other way. Clips
without a name in the file are called `clip0`, `clip1`...

## Blend shapes (morph targets)

Morph targets of a glTF model (facial expressions, a blink, a muscle bulge) play with the clips that animate
their weights, blend like the pose when the clip changes, and can be set by hand:

```
list_animations   {id: 1}                                  # ... morph_targets: ["smile", "blink", ...]
set_morph_weights {id: 1, weights: {"smile": 1, "blink": 0.5}}
set_morph_weights {id: 1, weights: {"2": 0.3}}             # by index
set_morph_weights {id: 1, weights: {"smile": null}}        # back to what the clip says
set_morph_weights {id: 1, weights: {}, clear: true}        # all back to the clip
animation_state   {id: 1}                                  # ... morph_weights: {smile: 1, blink: 0.5, ...}
```

Names come from the file (`mesh.extras.targetNames`, as Blender and most exporters write them); targets without
a name are called `target0`, `target1`... A name shared by several meshes (a face split into parts) sets all of
them. Weights set by hand stay until given back; they are not saved with scenes. A model needs no clip for this:
setting weights is enough to start animating it. Positions and normals of the targets are used (tangents are not),
applied on the GPU in the same pass as the skinning.

People made by the [Character Studio](CHARACTER_STUDIO.md) (`create_character`) come with 28 face blend shapes
(blinks, brows, smile, frown, jaw and the 15 cinematics visemes), and other spellings work too (`mbp`, `oo`,
`brow_raise`...). Their twist bones carry `extras.twist {driver, axis, fraction}` in the node. Any model with such
extras has the twist applied after posing, which spreads a forearm's roll along it.

## Scripts

    play_anim(id, clip)          loop a clip
    play_anim_once(id, clip)     play it once and hold the last pose
    stop_anim(id)                back to the rest pose
    set_anim_speed(id, speed)
    get_anim(id) -> clip name

For example a fox that walks until the player comes close, then stops to look:

    fn init() { play_anim(ID, "Walk"); }
    fn update(dt) {
        let near = distance_to_player(ID) < 6.0;
        if near && get_anim(ID) != "Survey" { play_anim(ID, "Survey"); }
        if !near && get_anim(ID) != "Walk" { play_anim(ID, "Walk"); }
    }

## Feet on the ground, reaching, other models' clips

`foot_ik: true` plants a humanoid's feet on the ground and props under it (turned to the slope, hips lowered,
no sliding); `set_ik_target {id, chain: "hand_r", target | entity}` reaches for a point or an object and
`chain: "head"` looks at it; `animation_source: "other.glb"` plays another humanoid model's clips on this one,
and `retarget_animation` writes them into a new file. `humanoid_map` shows which bone is which. All of it is
described in [IK.md](IK.md).

## Rag dolls and interactions

The last stages of the pose are a character's interactions and its rag doll: sitting, carrying, opening doors,
gripping a steering wheel and looking at whoever talks ([INTERACTIONS.md](INTERACTIONS.md)), and going limp,
staggering when pushed and getting up again ([RAGDOLL.md](RAGDOLL.md)). Both work on any humanoid glTF model.

## Colours

On GPUs with texture arrays a model's textures (base colour, normal, metallic-roughness, occlusion, emissive)
are drawn per pixel, up to `texture_size` (see [RENDERING.md](RENDERING.md#textured-materials-pbr-up-to-8k)).
Elsewhere, and while the textures stream in, the base colour texture sampled at each vertex stands in. This
applies to every glTF model, animated or not. The entity's `color` multiplies it: use `[1, 1, 1]` for the model's own colours.

## Crowds: GPU skinning and level of detail

Skinning runs in a compute shader (`shaders/skin.wgsl`). Each model's bind-space vertices and bone weights are
uploaded once; per frame the CPU only works out each pose and its bone matrices (about 20 matrices for a
character), and one dispatch writes every posed character's vertices. Each animated entity keeps its own copy of
the model's vertices on the GPU, so it draws, casts shadows and is culled like any other entity.

Characters far away or out of view get a new pose less often (animation level of detail):

| Where the entity is (last frame) | New pose |
| --- | --- |
| within 20 m, in view or not | every frame |
| in view, within `anim_lod_distance` (default 60 m) | every frame |
| in view, up to 2x / 4x that distance / beyond | every 2nd / 4th / 8th frame |
| out of view | every 16th frame |

The clock of every clip still advances every frame (so `animation_state`, `animation_finished` and `step` are
exact and repeatable); only how often the picture is updated changes. A model at rest with no clip is posed once.

| Setting | Default | Meaning |
| --- | --- | --- |
| `animated_vertex_budget` | 4,000,000 | Most vertices of all animated entities together. Past it, new ones stand still in their rest pose (the console says so). Each vertex costs 32 bytes on the GPU and 32 in memory, plus 64 bytes per bone per entity. |
| `gpu_skinning` | true | Off skins on the CPU (the old way; also used if the entity vertex buffer is too big for the GPU to bind as one storage buffer). |
| `anim_lod_distance` | 60 m | See the table above; 0 poses every entity every frame. |

Measured on a 4-core cloud machine (lavapipe software GPU) with 200 CesiumMan characters (3,273 vertices, 20 bones
each), all posed every frame: the engine's animation step took 36.4 ms of CPU a frame with CPU skinning and
0.4 to 0.6 ms with GPU skinning (pose and bone matrices alone: 21.4 ms against 0.12 ms in a micro-benchmark). The HUD (`hud: true`) shows `animated N  posed M  Kk verts  gpu skinning`.

![200 animated characters skinned on the GPU](images/gpu_skinning_crowd.jpg)

**Ray-traced shadows.** With `raytracing` on, a skinned character's shadow follows its pose: each time the
compute shader writes a new pose into the entity vertex buffer, that character's ray tracing structure (BLAS) is
rebuilt in the same frame, after the skinning dispatch and before the scene's top-level structure is built
(`Skinner::last_ranges` -> `Rt::entity_vertices_changed`). wgpu 30 can only rebuild a BLAS, not refit one, so
moving meshes get fast-build structures and share a budget of 600,000 vertices of rebuilds a frame
(`raytrace::DYNAMIC_BLAS_VERTICES`); past it, the rest are rebuilt in the next frame. Animation level of detail
already spaces out the far and unseen characters' poses, so a crowd rarely reaches it. `get_state`
`render.rt.dynamic_builds` / `dynamic_deferred` count them.

![Skinned characters casting ray-traced shadows in their walking pose](images/gpu_skinning_rt_shadows.jpg)

### For engine code

The seam between making a pose and drawing it (`src/anim.rs`):

`anim::tick` runs every animated entity through the same steps each frame:

1. **Decide the pose.** `animgraph::drive` runs the entity's animation graph, if it has one (every frame, so its
   states, events and root motion stay exact); otherwise `Anims::advance` moves its plain clip's clock.
2. **Level of detail.** `anim::due(e, id)`: if the entity does not need a new pose this frame, the rest is skipped.
3. `Anims::pose(id, model) -> Vec<Trs>`: the local pose (one transform per node): the graph's output, or the clip
   blended from the one before. Post-processing (inverse kinematics) changes it here.
4. `anim::upload_pose(e, id, model, &pose, &morph)`: skin that pose (GPU palette, or CPU fallback). The final pose
   is kept in `Inst::pose`. Any pose works: a graph, inverse kinematics on top, a ragdoll.
- `Model::palette(pose, &mut mats)` gives the bone matrices; `Model::skin` is the CPU reference.

## Limits

- Four bones per vertex. One model may have up to 1,000,000 vertices; all animated entities together up to
  `animated_vertex_budget` (4.5 million by default).
- Cubic spline tangents are not used (cubic spline keys are played linearly). Morph target tangents are ignored.
- Layered and additive clips, blend spaces and root motion need an animation graph
  ([ANIMATION_GRAPHS.md](ANIMATION_GRAPHS.md)); a plain clip moves the limbs and the entity stays where you put it.
- Each animated entity holds its own copy of the model's vertices on the GPU (and in memory).
