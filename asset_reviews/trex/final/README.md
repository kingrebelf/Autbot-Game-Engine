# T-Rex: final review images

This folder is for review. The full pack is on max-ai-server in `Game Asset Paks/T-Rex/`. It holds:
- the GLBs
- 4K textures
- previews and GIFs
- the source `.blend` files and scripts

## Clip contact sheets

There are 14 sheets, `clip_<Name>.jpg`. Each is a textured preview seen from the side, showing 12 frames spread across the clip. Frame numbers are at 30 fps.

| Clip | Seconds | Mode | Ground speed (m/s) |
| --- | --- | --- | --- |
| Idle | 4.0 | loop | 0 |
| Idle_Look | 6.0 | loop | 0 |
| Walk | 1.6 | loop | 2.5 |
| Run | 0.733 | loop | 7.0 |
| Turn_Left | 2.0 | once | 0 |
| Turn_Right | 2.0 | once | 0 |
| Roar | 4.0 | once | 0 |
| Bite | 1.4 | once | 0 |
| Tail_Swipe | 2.2 | once | 0 |
| Stomp_Threat | 2.8 | once | 0 |
| Sniff_Ground | 4.0 | once | 0 |
| Eat | 2.5 | loop | 0 |
| Hit_React | 1.0 | once | 0 |
| Death | 4.0 | once | 0 |

The sheets are rendered from the baked export rig: 66 deform bones with no constraints. This is the same rig that is in the GLBs.

## Model

These are Cycles renders of the export file:
- `hero_34.jpg`
- `side.jpg`
- `head_mouth_open.jpg` (jaw at 45°)
- `teeth.jpg`
- `hand.jpg`
- `foot.jpg`

## Autbot Engine

These show `TRex_Autbot.glb` (vertex colours) running in the engine:
- `autbot_engine_close.jpg`: Idle from the side, at 3/4 and close on the head, plus Roar.
- `autbot_engine_clips.jpg`: twelve shots across the clips.

## Fixes since the model and rig review

- **Neck crest.** The scan noise on the neck crest is smoothed into a clean ridge with low scutes.
- **Hand claws.** They are longer, curved and pointed.
- **Knees.** Knee helper bones (`knee_L`, `knee_R`) each take half of the shin bend, which keeps volume at the knee in Run, Stomp_Threat and Death.
- **Jaw.** Idle and Walk rest at 0.8° open, a near-closed bite. The upper teeth overlap the lower lip and no tooth comes through it.
- **Death.** The fall ends with the body on its side and the head on the ground. The lower leg trails back.
- **Hip height.** It is unchanged at 3.70 m. The model is 12.27 m long and 6.28 m tall.
