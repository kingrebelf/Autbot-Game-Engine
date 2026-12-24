# Third-person character and camera

The player can be seen from outside: a body that walks, runs, sprints, crouches, jumps, falls, lands and swims,
turned to face where it goes, with an over-the-shoulder camera like modern third-person action games. It is the
base an open-world game (a crime game, an adventure) builds its player on.

First person stays the default, so existing games do not change. A game picks third person with the `view`
setting (saved with its scenes and save games); the player switches with `Tab` (or `R3` on a pad).

![Over the shoulder in the forest](images/third_person_forest.jpg)

## Switching

| How | First person | Third person |
| --- | --- | --- |
| Key | `Tab` | `Tab` |
| Gamepad | right stick press (`RS` / R3) | right stick press |
| Console | `view 1p` (or `view first`) | `view 3p` (or `view third`) |
| Agent | `set_settings {view: "first"}` | `set_settings {view: "third"}` |
| Scene / game | `"settings": {"view": "first"}` | `"settings": {"view": "third"}` |

`view toggle` is what the key runs. The 2.5D views (`iso`, `top`, `side`) draw the same body.

## Controls in third person

| Action | Keyboard and mouse | Gamepad | What it does |
| --- | --- | --- | --- |
| move | `W` `A` `S` `D` | left stick | moves relative to the camera; the character turns to face where it goes |
| look | mouse | right stick | orbits the camera round the character |
| run (default pace) | (nothing held) | stick fully pushed | 4.2 m/s; a lightly pushed stick walks |
| walk | hold `Alt` | push the stick a little | 1.7 m/s |
| sprint | hold `Shift` (the `run` action) | `LS` / L3 or `LB` / L1 | 7 m/s, with a slight widening of the view |
| crouch | hold `Ctrl` or `C` | `B` / Circle | crouched, 1.6 m/s; the capsule and the camera come down |
| jump | `Space` | `A` / Cross | with coyote time and a jump buffer (below) |
| aim | hold right mouse button | `LT` / L2 | the camera comes closer over the shoulder with a narrower view, the character turns to face where the camera looks and strafes |
| shoulder swap | `Q` | d-pad right | moves the camera to the other shoulder |
| zoom | mouse wheel | | camera distance (the `cam_distance` setting) |
| vehicle | `V` | d-pad up | get in (the body is hidden, the car's chase camera takes over) and out (beside the driver's door, the camera behind the character again) |

All of these are named actions (`sprint`, `walk`, `aim`, `toggle_view`, `shoulder_swap`) and can be rebound:
see [INPUT.md](INPUT.md).

## The controller

The walk is the player's own physics (`player.rs`: gravity of the body, water, tree trunks, rocks, entities,
standing on the terrain and on rock), with a third-person **motor** (`src/character/motor.rs`) that decides the
horizontal movement and the jumps:

- **Camera-relative movement.** Forward is where the camera looks; the character turns towards its movement at
  `char_turn_rate` degrees a second from a standstill, half of that at a sprint, easing into the new direction.
- **Aiming.** On the move it faces the camera's way and strafes, at most at `char_aim_speed`. Standing, the arms and
  chest follow the camera and the feet stay until it is some 50° off; then it steps round.
- **Acceleration curves.** Speed ramps up at `char_accel` to a run; the rest of a sprint builds up over a few strides
  (about half a second). It slows at `char_decel` m/s²; in the air the character steers with `char_air_control` of
  `char_accel`.
- **Slopes cost pace.** Uphill is slower (a fifth at 25°), very steep ways down a little too.
- **Walk, run, sprint, crouch.** Three paces plus a crouched pace; an analog stick moves proportionally.
- **Jumps** with **coyote time** (`char_coyote_time`: a jump still works for 0.15 s after walking off an edge)
  and a **jump buffer** (`char_jump_buffer`: a jump pressed up to 0.15 s before landing happens on landing).
  Holding the button does not bunny-hop; there is no double jump.
- **Slopes.** Ground steeper than `char_slope_limit` (48°) cannot be walked up; the character slides down it.
- **Steps.** Rock arches, sea stacks and fallen blocks leave the lowest 0.6 m of the body free, so ledges and
  stair-sized steps of rock are walked onto in both views; the terrain is followed wherever it is walkable.
- **Ground snapping.** Walking down a slope or off a small step, the character is pulled down to the ground (up to
  0.5 m) instead of bouncing into the air.
- **Landing.** A landing is detected with its falling speed: a small hop gives at the knees, a jump lands softly, a
  long fall goes down into a crouch.
- **Swimming** is the engine's own swimming, unchanged: wade, float, dive with crouch, swim up with jump.

## The camera

A spring arm (`src/camera3p.rs`) behind the character's head, offset over the shoulder:

- **Orbit** with the mouse or the right stick, pitch limited to `cam_pitch_min`..`cam_pitch_max`.
- **Smoothing** with exact critically damped springs: the same at any frame rate, no overshoot. The camera's
  horizontal position follows the character exactly (no lag, so no jitter at speed); its height is smoothed, which
  hides steps and the bob of landings.
- **Collision.** When the ground, a tree trunk, a boulder, a rock arch or stack, or an entity with a collider gets
  between the camera and the character, the arm is pulled in at once (never showing the inside of a trunk) and eases
  back out when the way is clear. A wall beside the head shortens the shoulder offset too.
- **Never under the ground, never astride the water.** The camera stays a little above the terrain, above the
  water surface (swell included) while the character's head is above it, and below it while diving.
- **Aim mode** (hold aim): closer (`cam_aim_distance`), further over the shoulder (`cam_aim_shoulder`), narrower
  field of view (`cam_aim_fov`).
- **Sprint field-of-view kick** (`cam_sprint_fov`, degrees at full sprint; 0 turns it off), and the view leads the
  character the way it runs (`cam_lead`).
- **No jumping about.** Feelers on both sides of the arm see a wall coming, above all on the side the camera turns to,
  and shorten the arm beforehand. A trunk or post passing between camera and character is let pass (0.35 s).
- **Slopes.** On the way down the camera rises, to see over the ground behind the character.
- **Gamepad.** When the look stick is let go for `cam_recenter` seconds the camera swings round behind the moving
  character and tips with the slope. It never does with a mouse, while aiming, or when running towards the camera.
- **Handheld** (`cam_handheld`, 0 by default): the small movements of a camera held in the hand.

![Aiming over the shoulder](images/third_person_aim.jpg)

## Settings

All are listed with their ranges by `describe_settings`, and travel with scenes and save games.

| Setting | Default | Meaning |
| --- | --- | --- |
| `view` | `first` | `first`, `third` (`1p` / `3p` accepted), `iso`, `top`, `side` |
| `cam_distance` | 3.4 m | head to camera |
| `cam_height` | 0.95 | orbit point height, fraction of the eye height |
| `cam_shoulder` | 0.55 m | side offset |
| `cam_aim_distance` / `cam_aim_shoulder` / `cam_aim_fov` | 1.9 m / 0.75 m / 50° | while aiming |
| `cam_sprint_fov` | 6° | extra view at full sprint |
| `cam_lead` | 0.45 m | how far the view leads at full sprint; 0 = off |
| `cam_recenter` | 1.2 s | gamepad: time before the camera swings round behind; 0 = never |
| `cam_handheld` | 0 | movement of a hand-held camera, 0 to 1 |
| `cam_smoothing` | 0.12 s | settling time; 0 = rigid |
| `cam_pitch_min` / `cam_pitch_max` | -70° / 60° | look limits |
| `cam_collision` | true | pull in when blocked |
| `char_walk_speed` / `char_run_speed` / `char_sprint_speed` / `char_crouch_speed` | 1.7 / 4.2 / 7 / 1.6 m/s | paces |
| `char_aim_speed` | 2.6 m/s | fastest pace while aiming; 0 = no limit |
| `char_accel` / `char_decel` | 18 / 22 m/s² | ground curves |
| `char_air_control` | 0.25 | steering in the air |
| `char_jump_speed` | 5.6 m/s | jump (about 0.8 m with `player_gravity_scale` 2) |
| `char_turn_rate` | 720°/s | turning to face the movement |
| `char_coyote_time` / `char_jump_buffer` | 0.15 / 0.15 s | jump forgiveness |
| `char_slope_limit` | 48° | steepest walkable ground |
| `char_crouch_height` | 1.15 m | eye height crouched |

The field of view outside aiming is the ordinary `fov` setting.

## The body: a generated person, or a game's own model

With no model set, the body is a **person** made by the [Character Studio](CHARACTER_STUDIO.md): the preset `marcus`.
It is made on another thread the first time third person is used (some seconds once, then it is cached in
`characters/cache/`); until then, and if it cannot be made, a plain **mannequin** of boxes and capsules stands in.
`set_player_character {model: "mannequin"}` keeps the mannequin. The body is hidden in first person and while driving.

**Other generated people:** `set_player_character {model: "character:<name>"}` uses a person made with
`create_character`, or a preset such as `character:ruth`. They bring the whole clip library, and their locomotion graph
has everything below. Their skirts,
coats and long hair move with the [cloth and hair simulation](CLOTH_AND_HAIR.md); a game's own model can name its
cloth in `data.cloth`.

### How a generated person moves

![The default person walking, and jumping off and running on (0.14 s between pictures)](images/people_motion.jpg)

- **Feet keep to the ground.** Six gaits from a slow walk to a sprint, eight directions of walking and running and four
  of crouching blend by `speed` and `direction` with their steps in time. The playback rate comes from the blend's own
  stride, so the feet go exactly as fast as the ground at any speed and mix.
- **Standing** it breathes, and every 12 to 23 seconds looks round or shifts its weight. **Turning on the spot** it
  steps round.
- **In the air**: take-off, fall, and a soft or a deep landing by the falling speed. **In water** it swims or treads.
- **The body has weight** (`src/character/body.rs`): it leans into starts, stops and turns, gives at the knees when it
  lands on the run, and looks where the camera looks. All of it on critically damped springs.
- **Aiming** is a layer: the arms hold the aiming clip and the chest points it at what the camera's centre sees, up,
  down and to the side, whatever the legs are doing.

### A game's own model

A game sets its own body, a glTF/glb model with animation clips, with `set_player_character`:

    set_player_character {model: "models/hero.glb", scale: 1,
                          clips: {idle: "Idle", walk: "Walk", run: "Jog", sprint: "Sprint", jump: "Jump_Start",
                                  fall: "Falling", land: "Land", crouch_idle: "Crouch", crouch_walk: "Crouch_Walk",
                                  swim: "Swim", swim_idle: "Tread", aim: "Aim_Idle",
                                  walk_back: "Walk_Back", walk_left: "Strafe_L", walk_right: "Strafe_R"}}

- Any slot left out falls back: sprint → run → walk, run → walk, crouch_walk → walk, crouch_idle → idle,
  jump → fall → idle, fall → jump → idle, land → idle, swim → walk → idle, aim → idle. A slot with no clip at all
  stands in the model's rest pose.
- Clips named like the slot are found without a map (`Walk`, `Armature|Run`, `walk_loop`), and a model with a single
  clip plays it whenever the character moves.
- `clip_speeds: {walk: 1.4, run: 4.0}` gives the ground speed at which each clip plays at speed 1; playback speed
  follows the actual ground speed (0.3x to 3x) so the feet slide as little as the clip allows.
- **Animation graph.** When the model has an idle clip and a walk or run (by the map or by name), the body is driven
  by a default locomotion [animation graph](ANIMATION_GRAPHS.md) instead: idle, walk, run and sprint blend by
  `speed` with their feet in step (each at its `clip_speeds` speed), with crouch, air and swim states added when the
  model has clips for them. The character writes the parameters `speed`, `direction`, `grounded`, `crouch`, `aim`,
  `state` (index of the action in the slot list) and `rate` (stretches the fastest clip above its speed) every frame;
  `anim_graph_state {id}` on the body shows them. Other models (no idle, or a single clip) play clips by name as above.
- The body has `foot_ik` on, so its feet meet slopes and props ([IK.md](IK.md)).
- The body, the mannequin too, uses things in the world with the `{interact}` button (E, or the west face button):
  doors, seats, vehicles, pickups and people; it steps over and vaults low obstacles
  ([INTERACTIONS.md](INTERACTIONS.md)). Long falls and fast cars knock it down as a rag doll ([RAGDOLL.md](RAGDOLL.md)).
- `yaw_offset` (degrees) turns a model that does not face +Z; `offset` (metres) raises or lowers it so its feet
  meet the ground; `color` tints it.
- `model: "default"` (or `""`) goes back to the default person, `model: "mannequin"` to the plain built-in figure.

The reply lists the clip each slot resolved to and warns about names the model lacks. The setting is saved with
scenes (`"character": {...}`), so a game's start scene carries its player model. The body is an entity tagged
`player_body` (it appears in `query_entities`, is not saved with the scene's entities and is recreated if deleted).

For example with the Khronos sample Fox (clips Survey, Walk, Run; about 100x too large, facing +Z):

    set_player_character {model: "models/Fox.glb", scale: 0.012, clips: {idle: "Survey"}}

## Agents

- `get_state` has `camera.view` and `character`: `grounded`, `speed`, `vertical_speed`, `stance` (`stand` /
  `crouch`), `action` (the animation slot in use: idle, walk, run, sprint, jump, fall, land, crouch_idle,
  crouch_walk, swim), `direction` (degrees from facing), `aiming`, `sliding`, `swimming`, `facing_yaw_deg`,
  `model`, `clip`.
- `character_state` gives the same plus the camera (distance, shoulder, blocked, fov).
- `set_input` and `play_test` steps take `sprint`, `walk` and `aim` besides `forward`, `right`, `jump` and
  `crouch`; `set_input {actions: ["aim"]}` holds an action by name.

A scripted check that the character runs, sprints and jumps:

    set_settings {view: "third"}
    play_test {steps: [{seconds: 2, forward: 1}, {seconds: 2, forward: 1, sprint: true},
                       {seconds: 0.1, forward: 1, jump: true}, {seconds: 1.5}],
               checks: [{state: "character.grounded", op: "==", value: true}]}

## For engine developers

| File | What |
| --- | --- |
| `src/camera3p.rs` | `Spring`, `Rig`, `clearance` (collision along the boom); the world is reached only through two closures, so it is unit-tested without a planet |
| `src/character/motor.rs` | the locomotion rules; `player.rs` calls `Motor::step` in its walk when `Player::motor` is set |
| `src/character/mod.rs` | per-frame glue (`pre_update` before the player moves, `tick` after), the camera's collision and clamps, the body entity, tools, scene save/load |
| `src/character/animation.rs` | **`drive_animation`: the only place the character talks to the animation system** |
| `src/character/body.rs` | leaning, landing, aiming and looking over the graph's pose, and when idle variations play |
| `src/charstudio/human/clips.rs` | the clip library and fitting it to a person |
| `src/character/mannequin.rs` | the plain built-in body and its procedural poses |

`drive_animation` builds the default locomotion graph for the model (`locomotion_graph`) and writes its parameters
from `LocoState` (`graph_params`); for models whose clips do not allow a graph it picks clips by name and sets
`animation`/`animation_speed` on the body entity.

## Not done yet

- Ledges of entities (crates, building parts) cannot be stood on: entity colliders push the walker sideways only,
  as in first person.
- In first person `V` still seats the player at once; the walk to the door and the climb in are third person only.
- The camera's collision does not see vehicles.
