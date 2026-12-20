# Rag dolls

Any humanoid character can go limp and fall, be pushed and stagger, and get back up: glTF characters with a
humanoid skeleton (see [IK.md](IK.md) for the bone map) and the player's body, whether that is the built-in
mannequin or a game's own model ([CHARACTER.md](CHARACTER.md)).

![The player's mannequin knocked down as a full rag doll](images/ragdoll_player.jpg)

## How the body is built

When a character is first rag-dolled the engine builds a body for its skeleton (`src/ragdoll.rs`) and keeps it
for the model:

- **Twelve parts:** pelvis, spine, chest, head, upper and lower arms, upper and lower legs. Each is a capsule from
  its bone to the next mapped bone, with a radius in proportion to the character's height (thicker for the torso,
  thinner for the forearms).
- **Mass** is shared out by the usual human proportions (Winter's tables: the thighs about 10% each, the head 8%,
  the trunk about half). The total is 75 kg for a 1.75 m person, scaled with the cube of the height, or `mass`.
- **Joints** have human limits: ball joints with cone and twist limits for the hips, shoulders, spine, chest and
  neck; hinges for the knees (bend backwards only) and the elbows (bend forwards only). Joined parts do not collide
  with each other.
- **The world:** the parts lie on the terrain (a small height field kept under the body) and on static entities
  with colliders near it (walls, tables, cars that stand still). The simulation runs at 120 Hz in its own physics
  world, so it does not disturb other rigid bodies.

Skeletons that are not humanoid (no hips, legs and spine found) are refused with a message.

## Modes

| Mode | What it does |
| --- | --- |
| `full` | Limp: a death, a big hit, a long fall. Every part is simulated. When the body has lain still for `get_up_delay` seconds (default 1) it gets up, unless `get_up: false` (dead). |
| `powered` | An active rag doll: every part is driven towards the pose the animation wants with `strength` 0..1 (a spring and damper on each part). Pushes make it stagger and it recovers; a hit weakens the drive for `recover` seconds. A push of the whole body above `ragdoll_knockdown` m/s (default 2.5) knocks it down into `full`. Strength 0 is as limp as `full`. |
| `off` | Blend back to the animation. From `full` the body first turns to lie face up or face down, plays a get-up clip if the model has one (a clip named like `getup`, `get_up`, `stand_up`, with `back`/`up` or `front`/`down` for the way it lies) and otherwise blends from the lying pose to the animation over about 1.2 s while the character is moved to where the pelvis came to rest. |

**Partial rag doll:** `powered` with `bones: "upper"` (or `"lower"`, `"arms"`, `"legs"`, or a list of part
names) simulates only those parts; the rest keep the animation and the simulated parts hang off them. A push with
no mode on a character that is not rag-dolled is a **hit reaction**: the upper body is pushed, staggers, recovers
and the rag doll switches itself off.

The rag doll is the last stage of the animation pipeline: clips or the animation graph make a pose, foot IK and
interactions change it, then the rag doll replaces the simulated parts (blended by its weight) before skinning.

## The player

The player's body can be rag-dolled like any other (`id: "player"`, the default). While it is, the player cannot
move; the camera follows the pelvis, and when it gets up the player stands where the body lies.

In third person the engine rag-dolls the player by itself:

- **Long falls:** landing at the speed of a fall from more than `ragdoll_fall_height` metres (default 8; 0 turns
  it off). Event `player_fell` either way.
- **Vehicles:** a moving car that touches the character at more than `ragdoll_vehicle_speed` m/s (default 4) knocks
  it down, pushed with the car's velocity. This works for NPC characters too. Event `vehicle_hit_character`. The
  car itself is not slowed by the hit (the soft-body car and the rag doll are separate simulations).

In first person there is no body to show, so neither happens.

## Tools

`ragdoll {id, mode, strength?, impulse?, velocity?, bones?, get_up?, get_up_delay?, recover?, mass?}`

```json
{"method": "ragdoll", "params": {"id": 42, "mode": "full", "impulse": {"part": "chest", "vector": [0, 40, -180]}}}
{"method": "ragdoll", "params": {"id": 42, "mode": "powered", "strength": 0.6}}
{"method": "ragdoll", "params": {"id": 42, "impulse": {"point": [3.2, 41.5, -7], "vector": [120, 0, 0]}}}
{"method": "ragdoll", "params": {"id": "player", "mode": "full", "get_up": false}}
{"method": "ragdoll", "params": {"id": 42, "mode": "off"}}
```

- `impulse.vector` is in newton seconds in the site frame (x east, y up, z south). 75 kg pushed with 150 N s moves
  at 2 m/s. `impulse.part` (or `bone`) names a part; `impulse.point` pushes the part nearest the point, at the point.
- `velocity` starts the whole body moving (thrown, hit by a car).

`ragdoll_state {id}` reports the mode, phase (`starting`, `active`, `settled`, `getting_up`), drive strength,
whether it lies face up or down, the pelvis position, the total mass and height, and per part its mass, length,
position, speed, joint kind and whether it is simulated.

Scripts: `ragdoll(id, mode)` with `"full"`, `"powered"` or `"off"`; id `-1` is the player.

Events: `ragdoll_started {id, mode, reason}`, `ragdoll_settled {id, position, face}`, `got_up {id, position,
clip}`, `player_fell {speed, height_equivalent_m}`, `vehicle_hit_character {id, vehicle, speed_ms}`.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `ragdoll_fall_height` | 8 | Metres of fall that knock the player down in third person (0: never). |
| `ragdoll_vehicle_speed` | 4 | m/s at which a moving car knocks a character down (0: never). |
| `ragdoll_knockdown` | 2.5 | m/s of whole-body push that turns a powered rag doll into a full one. |

## Limits

- Parts collide with the ground and static entities, not with dynamic rigid bodies, other rag dolls or trees.
- Hands, feet and fingers follow their forearm and shin; there are no separate hand and foot bodies.
- The car that knocks a character down is not slowed or dented by it.
- Water does not hold a rag doll up; it sinks to the bottom like on land.
