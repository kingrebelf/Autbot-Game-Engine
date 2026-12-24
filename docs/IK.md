# Inverse kinematics, foot planting and retargeting

Animated glTF characters (see [ANIMATION.md](ANIMATION.md)) can adapt their pose to the world: their feet stand
on sloped ground, steps and props instead of floating or sinking, they stop sliding while a foot is down, they
reach for points and objects with their hands, and they look at things. Clips made for one skeleton can be
played on another (retargeting).

All of this is a pose post-process: each frame the clips or the animation graph decide a pose, IK changes it,
then it is skinned on the GPU.
Entities that use none of it cost nothing.

![Foot IK on a 26 degree slope: without (left) and with (right)](images/foot_ik.jpg)

## Humanoid bone map

Foot IK, the named reach chains and retargeting need to know which bone is which. The engine works it out from
the bone names and the hierarchy, for the usual conventions:

| Convention | Example names |
| --- | --- |
| Mixamo | `mixamorig:Hips`, `mixamorig:Spine1`, `mixamorig:LeftUpLeg`, `mixamorig:LeftLeg`, `mixamorig:LeftFoot`, `mixamorig:LeftToeBase` |
| Unreal / Quaternius (the UE-style ~65-bone skeleton) | `pelvis`, `spine_01`..`spine_03`, `neck_01`, `Head`, `clavicle_l`, `upperarm_l`, `lowerarm_l`, `hand_l`, `thigh_l`, `calf_l`, `foot_l`, `ball_l` |
| Blender / Rigify-style | `hips`, `spine`, `chest`, `upper_arm.L`, `forearm.L`, `hand.L`, `thigh.L`, `shin.L`, `foot.L`, `toe.L` |
| VRM | `J_Bip_C_Hips`, `J_Bip_L_UpperLeg`, `J_Bip_L_LowerLeg`, `J_Bip_L_Foot`, `J_Adj_L_FaceEye` |
| Numbered chains (Khronos CesiumMan, RiggedFigure) | `torso_joint_1`, `leg_joint_L_1`..`_5`, `arm_joint_L__4_`..`__2_`, `neck_joint_1`, `neck_joint_2` |

Twist, roll, IK-helper, finger and end bones are ignored. Limbs are found as chains (a numbered chain is read
from the top, whatever its numbers say), the hips are where the legs meet, and the spine is what lies between the
hips and the neck (spine, chest, upper chest).

```
humanoid_map {mesh: "models/hero.glb"}
# {convention: "mixamo", humanoid: true, legs: true, arms: true,
#  bones: {hips: "mixamorig:Hips", foot_l: "mixamorig:LeftFoot", ...}, missing: ["eye_l", "eye_r"],
#  forward: [0, 0, 1], leg_length: 0.88, nodes: 67}
```

The bones are `hips spine chest upper_chest neck head eye_l eye_r`, and for `_l` and `_r`: `shoulder upper_arm
lower_arm hand upper_leg lower_leg foot toes` (VRM names such as `leftUpperLeg` are accepted too).

When detection gets a bone wrong, override it (a node name or index; `null` removes a bone):

- for one entity: its data, `update_entity {id, data: {humanoid_map: {head: "Head_jnt", toes_l: null}}}`;
- for a model everywhere: a file beside it named `<model>.humanoid.json`, e.g. `hero.glb.humanoid.json`
  holding `{"hips": "root_pelvis"}`;
- to try one out: `humanoid_map {id, override: {...}}`.

## Foot planting

```
spawn_entity {mesh: "models/hero.glb", position: [10, 0, 5], snap_to_ground: true, animation: "idle", foot_ik: true}
ik_state {id: 1}
# {foot_ik: true, feet: {pelvis_offset: -0.105, feet: {left: {contact: true, locked: true, ground: 197.46,
#   lift: 0.003, offset: 0.091}, right: {...}}}, targets: []}
```

With `foot_ik: true` (an entity field, saved with scenes; the setting `foot_ik` turns it off everywhere), each
frame and for each foot:

1. The ground under the animated foot is found: the terrain (height and slope normal) and the colliders of
   entities near the character (the shapes the physics gives them: boxes, spheres, cylinders, cones), so feet
   stand on crates, steps and rocks. Other animated characters are not stood on.
2. The foot is moved up or down by how far that ground is above or below the character's own floor (its
   origin), keeping the height the clip gives it, and turned to the slope while it is near the ground.
   A character far above the ground (jumping) is left alone.
3. The pelvis comes down by as much as the lower foot has to go down, and further if a leg could not otherwise
   reach (the "full-body" part): the uphill leg bends, the downhill leg stays as the clip has it.
4. Contact is read from the clip: a foot whose ankle is within a few centimetres of its rest height, and which does not swing ahead of the body, is down.
   While it is down the ball of the foot is locked where it touched in the world, and the heel can lift (it still follows the ground's height), which
   stops foot sliding when the entity moves at a different speed than the clip. When the clip lifts it, the lock
   blends out; a lock that falls too far behind is dropped.
5. Two-bone IK puts each foot on its target, with the knee kept in the plane it has in the clip.

Every change is smoothed over time (no popping on steps); the pelvis goes down at once and comes up gently.

## Reaching and looking

```
set_ik_target {id: 1, chain: "hand_r", target: [12.1, 198.9, 4.6]}
set_ik_target {id: 1, chain: "hand_l", entity: 7, offset: [0.4, 0.1, 0], blend_time: 0.5}   # a door handle
set_ik_target {id: 1, chain: "head", entity: 0}       # look at entity 0 (or a point)
set_ik_target {id: 1, chain: "tail_05", root: "tail_01", target: [...]}   # any chain by bone name
clear_ik_target {id: 1, chain: "hand_l", blend_time: 0.4}
clear_ik_target {id: 1}                                # let go of everything
```

- Chains: `hand_l`, `hand_r`, `foot_l`, `foot_r` (two-bone IK on the humanoid map), `head` (look at), or any bone
  name: the chain runs from `root` (default: two bones up) to it, solved with two-bone IK for three joints and
  FABRIK for more (spines, tails, tentacles).
- `target` is a point in the site frame; `entity` follows an entity every frame, plus `offset` in that entity's
  own frame (scaled with it). Two hands on one entity carry it; a hand on a wheel's rim holds the wheel.
- `weight` (0 to 1) blends between the clip's pose and the target; `blend_time` is how long the weight takes
  to get there, both ways.
- `pole` is a point the elbow or knee should point at; by default the limb keeps the bend the clip gives it.
- The look turns the spine, chest, neck and head together (about 8, 12, 12, 25 and 43 percent of the turn), at
  most 75 degrees in all; eyes aim at the target within 30 degrees. A target far behind fades the look out instead
  of snapping round.
- Reach targets are kept in memory, not in scenes.

## Retargeting

Clips made for one humanoid can play on another, whatever their bone names, bind orientations and proportions.

![One walk clip on three skeletons: Mixamo Xbot (its own), Khronos CesiumMan and the Soldier (retargeted)](images/retarget.jpg)

```
spawn_entity {mesh: "models/cesium_man.glb", animation_source: "models/xbot.glb", animation: "walk", ...}
list_animations {id}                                   # the clips of xbot.glb
retarget_animation {from: "models/xbot.glb", to: "models/hero.glb", clips: ["walk", "run"], out: "models/hero_moves.glb"}
```

How it works: each humanoid bone takes the source bone's rotation relative to the source's rest pose, measured in
model space, and applies it to the target bone's rest pose. A per-bone correction first lines up the target's rest
directions with the source's, so a T-pose clip plays right on an A-pose rig and bind orientations do not matter.
The hips' movement is scaled by the ratio of the hip heights; every other bone keeps the target's own lengths; a
model facing another way keeps its own facing. Bones without a humanoid role (fingers, twist bones, props) keep
their rest pose.

The clips are baked at 30 frames a second. With the entity field `animation_source` they are made the first time
an entity needs them and kept in memory (`list_animations` and `play_animation` then see those clips).
`retarget_animation` with `out` writes a copy of the target model with the clips added (a `.glb` stays a `.glb`
with the data in its binary chunk; a `.gltf` gets an embedded buffer and must be written into its own folder, as
its textures and buffers are shared); without `out` it fills the same memory cache. A clip whose name the target
already has is written as `<name>_retargeted`.

## Scripts

There are no script functions for IK yet: set `foot_ik` and `animation_source` with `spawn_entity`,
`update_entity` or in a scene file, and reach targets with the tools.

## Limits

- Humanoids only for foot IK and retargeting (a quadruped's hind legs are found as legs; its front legs are not
  planted). Named bone chains work on any skeleton.
- Feet are planted on the ground and entity colliders, not on vegetation, water or other animated characters.
- Contact comes from the foot's height in the clip; there are no animation events yet.
- Non-uniform bone scales are averaged by the IK.
- Fingers are not retargeted. VRM files' own humanoid table (an extension) is not read; their bone names are.
- Retargeting does not move root motion between characters other than the scaled hips.

## For engine developers

- `src/skeleton.rs`: `Skeleton` (names, parents, order, rest pose, world transforms) and the humanoid map.
- `src/ik.rs`: the solvers (`two_bone_points`, `two_bone`, `fabrik`, `chain_fabrik`, `look_at`), `Rig` (map and
  measurements per model), `plant_feet`, `reach`, and `apply`, the stage itself.
- `src/retarget.rs`: `plan`, `retarget_pose`, `bake`, `write_with_clips`, and the cached retargeted models.
- The stage runs in `anim::tick` after the pose is decided (graph or clip, `Anims::pose`) and the animation level
  of detail says the entity is due (`anim::due`), and before skinning (`anim::upload_pose`, GPU or CPU):
  `crate::ik::apply(e, id, &model, &mut pose, dt)`, where `dt` is the time since IK last ran on that entity (far
  characters are posed every few frames). An entity with `animation_source` runs its graph and IK on the
  retargeted model (`retarget::model_for`).
