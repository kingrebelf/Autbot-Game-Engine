# Contextual interactions

Characters use the world: they open doors and walk through, sit on chairs and benches, get into cars with their
hands on the wheel and their feet on the pedals, pick things up and carry them, step over logs and vault fences,
fit their feet to stair treads, and look at whoever is talking. It works for the player (in third person, see
[CHARACTER.md](CHARACTER.md)) and for NPC characters, with the built-in mannequin or any humanoid glTF model.

![The mannequin sitting on a bench, placed by its seat point](images/interaction_sit.jpg)

## Interaction points

Every usable thing offers one or more **points**. A point says, in the thing's own frame (metres; its rotation,
not its scale; its front is -Z):

| Field | Meaning |
| --- | --- |
| `id` | Name of the point (`seat`, `door_front`, `driver`...). |
| `kind` | `door`, `sit`, `vehicle`, `pickup`, `talk` or `use`. |
| `approach` | `[x, y, z]` where the character stands before using it. |
| `facing` | Compass yaw (degrees, 0 = the thing's -Z) the character turns to there. |
| `seat` | Hip point when seated (sit, vehicle). |
| `hands` | `[{chain, at}]`: IK targets for `hand_l`, `hand_r`, `foot_l`, `foot_r` or `head`. |
| `exit` | Where the character ends up afterwards (through the door, beside the car). |
| `anim` | A clip of the actor's own model to play while it uses the point (otherwise the pose is made procedurally with IK). |
| `radius` | How near (metres) the player must be for the prompt (default 1.8). |
| `prompt` | Prompt text; `{interact}` is drawn as the button for the device in use. |
| `duration` | Seconds the action takes. |

**Points come by themselves** for things the engine recognises, from `data`, the name, tags, mesh file name and the
placement rule ([PLACEMENT.md](PLACEMENT.md)):

- **Doors:** `data.door` (`{hinge: "left"|"right", open_angle}`) or a name with `door` or `gate` (not `doorframe`).
  A point on each side: the hand goes to the handle, the leaf turns on its hinge, away from the character, and the
  character walks through. An open door closes.
- **Seats:** `data.seat` (`[x, y, z]` or a height), the `chair` placement rule, or names like chair, bench, stool,
  sofa, couch, armchair, pew. The seat is the top of a low box or 0.46 m up; benches have a seat every 0.7 m.
- **Pickups:** `data.pickup: true`, names like item or loot, or dynamic entities up to 40 kg.
- **People:** humanoid glTF entities and entities tagged or named npc, civilian, resident, guard, police...
- **Vehicles:** every seat from `vehicle_seats` (BeamNG mods and the procedural cars alike).

`define_interaction {id, points}` gives an entity its own points instead (kept in `data.interactions`, so they
travel with scenes and prefabs); `clear: true` goes back to the automatic ones.

```json
{"method": "define_interaction", "params": {"id": 17, "points": [
  {"id": "lever", "kind": "use", "approach": [0, 0, -0.8], "facing": 180,
   "hands": [{"chain": "hand_r", "at": [0, 1.1, -0.2]}], "duration": 1.2, "prompt": "{interact} Pull the lever"}]}}
```

## What happens

An interaction goes through phases: **approach** (walk to the point: the player is walked there, an NPC far away
pathfinds with its own navigation first), **align** (turn to the point's facing), **enter**, **hold** and **exit**.

| Kind | Enter | Hold | Exit |
| --- | --- | --- | --- |
| `sit` | Turn the back to the seat and lower the hips onto it, knees bent, feet on the floor. | Seated. | Stand up and step off. |
| `vehicle` | Step in through the door, turn to face forwards, sit; hands go to the wheel at ten to two and feet to the brake and throttle. The player then drives (camera handed to the car). | Driving or riding. | Out beside the door, facing away from the car. |
| `door` | Reach for the handle; the leaf swings open with the hand on it. | | Walk through to the other side (`pass: false` only opens). |
| `pickup` | Bend (or crouch for low things) and grasp: one hand for small light things, both arms for heavy (over 5 kg) or big ones. | Carried in front; the character is slower (90% one-handed, 60% with both arms). | Put it down in front, or throw it. |
| `talk` | Both turn to each other and look at each other's heads. | | |
| `use` | Reach for the point's hand targets and play its clip. | | |

Without a clip the poses are procedural: sitting, bending and carrying adjust the hips, spine and legs, and hands,
feet and head are put on their targets with the IK solvers of [IK.md](IK.md). Everything blends in and out.

**Without points:** while the player runs at a low obstacle that stands on the ground (a log, a crate, a low wall
or fence, 0.25 to 1.1 m high and at most 1.2 m deep), the character **steps over** it (up to knee height) or
**vaults** it with a hand on the top (up to hip height). On **stairs** each foot that touches down is moved along
the tread so that heel and toe stand on the same step (stride adaptation in foot IK). Whoever speaks a line of
dialogue (`play_dialogue {speaker}` naming an entity, or `entity`) is looked at by the characters within 6 m, and
looks back at the nearest.

## The player

In third person the thing in front of the player within reach shows a prompt at the bottom of the screen
("[E] Sit", "[E] Open", "[E] Get in", "[E] Pick up", "[E] Talk"; the button follows the device: `E` on a keyboard, the
west face button on a pad). The action is `interact` (defined with those bindings if a game has not defined it;
`set_bindings` changes it). Pressing it again stands up, puts down or ends a talk; with aim held it throws what is
carried. `V` beside a car walks to the driver's door and gets in, and gets out again. The player cannot walk while
an interaction holds the body (sitting, getting in); carrying only slows it down.

## Tools

- `interact {target? | vehicle?, actor?, point?, action?, pass?}`: make the player (default) or an NPC entity use
  something. Without a target, what the player's prompt points at. `action: "stop"` stands up, gets out, puts down
  or ends a talk; `"drop"` and `"throw"` let go of what is carried.
- `list_interactions {near?, radius?, id?, vehicle?}`: the usable things near a place with their points in the site
  frame (approach, facing, seat, hand targets, exit, prompt), plus what the player's prompt points at.
- `interaction_state {actor?}`: each character's target, point, kind, phase and time, the pose it is given (sit,
  carry and bend weights, hand and foot targets, look), the player's prompt focus, a vault in progress, and who
  looks at whom.
- `define_interaction {id, points | clear}`.

```json
{"method": "interact", "params": {"target": 31}}
{"method": "interact", "params": {"actor": 52, "target": 31, "point": "seat_2"}}
{"method": "interact", "params": {"vehicle": 3}}
{"method": "interact", "params": {"action": "throw"}}
```

Scripts: `interact(actor, target)` (actor `-1` is the player; target `-1` ends the actor's interaction).

Doors raise `door_opened {id, position}` and `door_closed {id, position}` (and are heard).

Events: `interaction_started {actor, target, point, kind}` and `interaction_finished {actor, target, point, kind,
result, seconds}` (`result` is `done`, or why it stopped: `knocked down`, `could not find a way there`...); a
step-over or vault raises them too with `kind: "step_over"|"vault"`.

The setting `char_interactions` (default on) turns the player's prompt, step-overs and vaults off.

## Architect buildings

Doors cut by the architect (`plan_building`, `plan_settlement`) are openings in the walls, not door leaves, so
characters walk through them without an interaction. A hinged door is any entity recognised as a door: spawn a
thin box named `door` (or with `data.door`) in an opening to have one.

## Limits

- An NPC's interaction pose works on humanoid glTF models; other meshes are moved and turned but not posed.
- The vehicle seat pose is the same for every car; the hands follow the steering wheel's position, not its turning.
- Carried things do not collide while carried.
- Getting into a vehicle as an NPC seats the character but does not make it drive (use `vehicle_control` or traffic).
- An agent calling `vehicle_control` on the player's car takes it over, which ends the player's seat interaction.
- Step-overs and vaults are found on fairly level ground; running uphill at a fence does not vault it.
