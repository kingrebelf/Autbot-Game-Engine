# T-Rex: final review images (v1.1)

This folder is for review. The full pack is on max-ai-server in `Game Asset Paks/T-Rex/`, now at version 1.1. It holds:
- the GLBs
- 4K textures
- previews and GIFs
- `trex_controller.rhai`
- the source `.blend` files and scripts

## What changed in v1.1 (polish pass)

| Image | What it shows |
| --- | --- |
| `clip_Run.jpg` | The new heavy run at 7 m/s: longer stride, a short near-suspension phase, the pelvis dropping on contact, a forward lean, the tail swinging against the hips, the head held steady and the jaw bouncing slack on landing. Planted feet do not slide (measured slide while planted: 0.0 m/s). |
| `clip_Death.jpg` | The new death. The animal staggers, its knees buckle and it drops onto its belly, then rolls onto its left side. The flank, hip and jaw end on the ground (lowest points 0.00–0.01 m; chest 0.20 m) and the upper leg rests on the lower one. The tail settles last. The body moves 0.82 m sideways. |
| `death_before_after.jpg` | The last frame of Death in v1 and in v1.1, seen at 3/4 and at ground level. |
| `thigh_before_after.jpg` | The same pose skinned with the v1 weights and the v1.1 weights: Run frame 18 (the highest thigh swing) and Stomp_Threat frame 19. |
| `knee_closeup.jpg` | A close-up of the thigh and knee from the same renders. The round lump is smaller and the crease in front of the knee is softer. |
| `clip_Turns.jpg` | Turn_Left (root-bone yaw) and the new Turn_Left_InPlace (the root stays still and the game turns the entity). |
| `autbot_controller_test.jpg` | `trex_controller.rhai` in Autbot: two `turn_left` commands, then `die`. The yaw goes 0 → -90 → -180 along the clip's own curve, Idle comes back after each turn without a pop, and the corpse stays where it fell. Top row: views from above. Bottom row: views from the side. |

The fixes:
- **Thigh bulge.** New `hip_L`/`hip_R` helper bones each take half of the thigh swing, over a wider blend band between thigh and body. The rig now has 68 deform bones.
- **Clip offsets.** `manifest.json` now gives each clip's `yaw_delta_deg` and `end_offset_xz`. For Death, `end_offset_xz` is [-0.82, -0.02] and the corpse centroid moves [0.37, 0.04].

The other clip sheets are from v1. Their motion is unchanged; only the hip blending differs.

## Clips (16)

| Clip | Seconds | Mode | Ground speed (m/s) |
| --- | --- | --- | --- |
| Idle | 4.0 | loop | 0 |
| Idle_Look | 6.0 | loop | 0 |
| Walk | 1.6 | loop | 2.5 |
| Run | 0.867 | loop | 7.0 |
| Turn_Left / Turn_Right | 2.0 | once | 0 |
| Turn_Left_InPlace / Turn_Right_InPlace | 2.0 | once | 0 |
| Roar | 4.0 | once | 0 |
| Bite | 1.4 | once | 0 |
| Tail_Swipe | 2.2 | once | 0 |
| Stomp_Threat | 2.8 | once | 0 |
| Sniff_Ground | 4.0 | once | 0 |
| Eat | 2.5 | loop | 0 |
| Hit_React | 1.0 | once | 0 |
| Death | 5.0 | once | 0 |

## Model

These are Cycles renders of the export file:
- `hero_34.jpg`
- `side.jpg`
- `head_mouth_open.jpg` (jaw at 45°)
- `teeth.jpg`
- `hand.jpg`
- `foot.jpg`

## Autbot Engine

`autbot_engine_close.jpg` shows `TRex_Autbot.glb` (vertex colours) in the engine.

In v1.1, all 16 clips play in Autbot Engine 0.1.0. Headless at 1280x720 on an RTX 4090, the frame rate was 47–53 FPS and animation took 0.9–1.1 ms of CPU.
