# Animation

Entities whose mesh is a glTF model (`.gltf` or `.glb`) play the model's animation clips: skeletons
(skinned meshes, up to four bones per vertex) and parts that move on their own nodes (a propeller, a door).
Changing clip blends from the old pose over a quarter of a second.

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

On GPUs with texture arrays a model's textures (base colour, normal, metallic-roughness, occlusion, emissive)
are drawn per pixel, up to `texture_size` (see [RENDERING.md](RENDERING.md#textured-materials-pbr-up-to-8k)).
Elsewhere, and while the textures stream in, the base colour texture sampled at each vertex stands in. This
applies to every glTF model, animated or not. The entity's `color` multiplies it: use `[1, 1, 1]` for the model's own colours.

## Limits

- Skinning runs on the CPU every frame; all animated entities together may have up to 400,000 vertices.
- Morph targets (blend shapes) and cubic spline tangents are not used (cubic spline keys are played linearly).
- No layered or additive clips, root motion or inverse kinematics yet: the entity moves where you put it, and
  the clip moves its limbs.
- Each animated entity holds its own copy of the model's vertices on the GPU.
