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
```

The same three fields can be set directly: `animation` (clip name), `animation_speed` (1 as authored,
negative backwards) and `animation_once`, with `spawn_entity`, `update_entity`, `update_entities` or in a
scene file, so a scene or save remembers what each model was doing. A clip name that the model does not have is
refused by `play_animation` with a "did you mean", and printed to the console when set any other way. Clips
without a name in the file are called `clip0`, `clip1`...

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

## Colours

The engine draws vertex colours. A model's base colour texture is sampled at each vertex when it loads, so
textured models keep their colours (detail smaller than the triangles is lost). This applies to every glTF
model, animated or not. The entity's `color` multiplies it: use `[1, 1, 1]` for the model's own colours.

## Limits

- Skinning runs on the CPU every frame; all animated entities together may have up to 400,000 vertices.
- Morph targets (blend shapes) and cubic spline tangents are not used (cubic spline keys are played linearly).
- Layered and additive clips, blend spaces and root motion need an animation graph
  ([ANIMATION_GRAPHS.md](ANIMATION_GRAPHS.md)); a plain clip moves the limbs and the entity stays where you put it.
- Each animated entity holds its own copy of the model's vertices on the GPU.
