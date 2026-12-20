# Placement and the world validator

Objects in a world should rest where they physically can: a coffee cup on a table top, a vending machine on the
floor with room in front of it, a telephone on a wall, a hanging light under a ceiling, a car with every tyre on
the road, a building on a proper foundation with a door you can walk up to. Autbot understands these relationships
and can both **place** things correctly and **check** a whole world for floating, buried, intersecting and
implausible arrangements. The checks that game teams used to write as separate Python scripts are part of the engine.

Every operation is an agent tool (and the Studio editor calls the same tools):

| Tool | What it does | Changes the world |
| --- | --- | --- |
| `entity_bounds {ids}` | World boxes of entities (axis-aligned and oriented), mesh bounds, and the rule each falls under. | no |
| `place_on_surface {id \| mesh, near \| on \| ray, rule?, align_to_normal?, clearance?, keep_yaw?}` | Puts an entity in its correct resting pose and reports what holds it up. | yes |
| `placement_rules {name?, set?, reload?}` | Lists, adds or replaces placement rules. | rules only |
| `validate_world {region?, ids?, tag?, checks?, tolerance?}` | Reports placement issues. Emits `world_validated`. | no |
| `fix_world {issues \| region \| ids \| all, kinds?, dry_run?}` | Applies the automatic fixes. Emits `world_fixed`. | yes |

![Placement rules and validator](images/placement_validator.png)

## Bounds

`entity_bounds` gives each entity's oriented box (centre, half sizes, the entity's local axes) and its
axis-aligned box. The box comes from the mesh: primitives are 1 m across, glTF models and the architect's building
kit use their real vertex bounds (so a model whose origin is at its feet is boxed correctly), trees use their
archetype's size. Unknown meshes count as a 1 m cube. Rotation and scale are applied.

## Placing things

```json
{"method": "place_on_surface", "params": {"mesh": "models/coffee_cup.glb", "near": [12.4, 0.8, -3.1]}}
{"method": "place_on_surface", "params": {"id": 57, "on": 41}}
{"method": "place_on_surface", "params": {"id": 88, "ray": {"origin": [0, 10, 0], "dir": [0, -1, 0.2]}}}
```

- `near` is a point at (or a little above) the surface you mean. The search starts 0.5 m above it and goes down,
  so a cup given the table-top height lands on the table, not on a shelf above it. For ceiling rules the search
  goes up; for wall rules it looks sideways (3 m).
- `on` places it on that entity's top (or under it for a ceiling rule, against it for a wall rule).
- `ray` uses the first surface the ray meets: an upward face means resting on it, a downward face hanging under it,
  a side face a wall.
- Pass `mesh` (and any `spawn_entity` fields in `spawn`) instead of `id` to spawn and place in one call.

What it does, by rule:

- **Resting** (floor, horizontal surface, terrain, pavement): the object keeps its heading and comes down until the
  highest point of the surface under its footprint touches its bottom (on a slope it rests on the uphill side, never
  sunk). Upright rules stay upright; others can follow the surface normal (`align_to_normal`). Only surfaces of an
  allowed kind count: a chair given a point over a table goes to the floor under it.
- **Front clearance** (vending machines 1 m, chairs 0.6 m seat): if the front is blocked the object turns in 45 degree
  steps to the heading with the most room (`keep_yaw: true` keeps it as it is).
- **Wheels** (vehicles): the ground is sampled under the four tyres, a plane is fitted through them, the body is
  tilted to it (up to the rule's tilt limit) and lowered until the first tyre touches; each tyre's gap is reported.
- **Ceiling** (hanging lights): hung with its top against the underside of the ceiling (plus
  `data.placement.cord_length`).
- **Wall** (sconces, pictures, telephones): flat against the nearest wall with its front facing out of it.
  Telephones use a wall within 1.5 m if there is one, else the furniture below.

The entity is moved (with `snap_to_ground` turned off, since its height is now exact) and the reply says what
holds it up (`support.on`, the kinds of surface, slope), how many of its bottom sample points touch, the clearance
zones (`ok`, `blocked_by`) and, for vehicles, each tyre's gap.

## The rule table

Rules live in `rules/placement.json` (compiled into the engine; a `rules/placement.json` in the working directory
is merged over it, `placement_rules {reload: true}` re-reads it, `placement_rules {set: {...}}` adds a rule until
the engine stops). An entity's rule is, in order:

1. `data.placement`: a rule name (`"telephone"`) or an object `{rule, ...}`;
2. a tag `placement:<rule>` (or a tag equal to a keyword);
3. the first rule with a keyword in the entity's name, mesh file name or tags (whole words; plurals match);
4. `generic`.

| Rule | Examples | Support | Notes |
| --- | --- | --- | --- |
| `marker` | marker, trigger, zone | none | may float and overlap |
| `pavement` | road, street, pavement, square, bridge | none (draped) | offers `pavement` to others; overlap allowed |
| `ground_cover` | field, rug, carpet, decal | none | overlap allowed |
| `floor_slab` | floor, slab, deck, platform, plinth | terrain, floor | needs a foundation; offers `floor` |
| `vehicle` | car, truck, van, bus, cart | wheels on terrain, pavement or floor | follows the slope up to 25 degrees |
| `streetlight` | streetlight, lamppost, bollard, hydrant, bus stop | pavement, terrain, floor | upright within 2 degrees, may be anchored 0.6 m deep |
| `hanging_light` | chandelier, pendant, ceiling light | ceiling | a light: flagged `light_unattached` if loose |
| `wall_mounted` | sconce, picture, mirror, clock, switch | wall | |
| `telephone` | phone, telephone, payphone, intercom | wall or horizontal surface | |
| `vending_machine` | vending, kiosk, atm, fridge, arcade | floor, pavement | 1 m clear in front |
| `chair` | chair, stool, bench, sofa | floor, pavement | 0.6 m seat clearance in front |
| `furniture` | table, desk, shelf, bed, cabinet | floor, pavement | upright |
| `small_item` | cup, mug, plate, bottle, book, table lamp, box | horizontal surface | upright within 5 degrees, 2 cm gap tolerance |
| `door` | door, gate, entrance | floor, terrain | 1 m clear in front; overlap with its wall allowed |
| `building` | building, house, shop, barn, tower, landmark | terrain, pavement, floor | needs a foundation and a reachable entrance; may sit 4 m deep |
| `wall` | wall, fence, hedge, railing | terrain | needs a foundation along its length |
| `tree` | tree, bush, palm (`tree:` meshes) | terrain | may lean and be rooted 1.5 m deep; intersections use the trunk |
| `rock` | rock, boulder, log, stump | terrain | may be bedded 2 m deep |
| `generic` | anything else | anything below it | must not float |

Rule fields: `name`, `about`, `keywords`, `support` (list of `floor`, `horizontal_surface`, `wall`, `ceiling`,
`terrain`, `pavement`, `wheels`, `any`; empty means it may float), `upright`, `align_to_normal`, `max_tilt_deg`,
`gap_tolerance` (largest gap that still counts as touching), `max_sink` (how deep it may sit), `clearance`
(`front`, `seat`, `around`, `above`, metres), `foundation`, `door`, `allow_overlap`, `light`, and `provides`
(`floor` or `pavement`: what its top offers others).

What counts as which support:

- **terrain**: the ground. It is also a **floor** and a **horizontal surface** where it slopes 30 degrees or less.
- **horizontal_surface**: any upward face (a table top, a crate, a floor).
- **floor**: an upward face of something that offers `floor` or `pavement`, or is at least 4 m² across, or level terrain.
- **pavement**: the top of something whose rule offers `pavement` (roads, squares).
- **wall** / **ceiling**: a side face / an underside of another entity.
- **any**: any of these. Parts of one assembly (the same rule, or parent and child) always support each other, so
  a lamp head on its own pole is fine.

Add a rule, for example crates that must stand on a floor:

```json
{"method": "placement_rules", "params": {"set": {"name": "crate", "keywords": ["crate", "pallet"], "support": ["floor"], "upright": true, "max_tilt_deg": 2}}}
```

Per entity, `data.placement` may also hold `ignore: true` (skip it), `allow_overlap: true`, `underwater: true`
and `cord_length` (metres) for hanging lights. A `no_validate` tag also skips an entity.

## Validator issue kinds

`validate_world` returns `{ok, summary, checked, total, counts, issues: [{id, kind, severity, message, suggestion,
position, ...}]}`, errors first. `ok` is false when there is any error.

| Kind | Severity | Meaning | `fix_world` |
| --- | --- | --- | --- |
| `bad_transform` | error | NaN or infinite position or rotation, or a zero scale | resets it |
| `floating` | error (> 0.25 m) / warning | nothing within the rule's gap tolerance under it (for vehicles: per tyre; for wall and ceiling rules: not attached) | drops it onto its support |
| `light_unattached` | error | a light (an entity with a light, or a hanging-light rule) that hangs from nothing | attaches it |
| `buried` | warning / error | sunk into the ground deeper than the rule's `max_sink` | lifts it |
| `in_terrain` | error | entirely inside the terrain | lifts it onto the ground |
| `intersecting` | warning / error (> 0.25 m) | two solid entities overlap by more than `tolerance` (default 5 cm). Reported on the smaller one, with `other` and `depth`. Not reported between parent and child, between non-collider entities, rules that allow overlap, or the interlocking parts of one architect settlement (except building against building). | nudges the smaller one out and settles it |
| `unsupported` | error | its centre of mass is outside what holds it up (it would tip off the table edge) | slides it back onto the support |
| `wrong_support` | warning | it rests on the wrong kind of surface (a vending machine on a table, a streetlight on a roof, a tyre on a crate) | skipped: choose a place with `place_on_surface` |
| `tilted` | warning | an upright object leans beyond its rule, or stands on ground steeper than it may | stands it upright |
| `blocked_clearance` | warning | its front / seat / around / above zone is blocked by a solid entity or rising ground | turns it to open space if a heading has room |
| `inaccessible_door` | error | the door sill is more than 0.45 m above the ground with no steps, the ground is above the sill, something stands in the doorway, or no walkable way (1 m grid flood fill around walls, buildings, water and cliffs) leads to open ground or a road within `door_radius` (25 m) | skipped |
| `no_foundation` | error (> 0.5 m) / warning | a building, wall or slab with a gap under part of its footprint (the ground under it is not level and nothing fills it) | adds a plinth under it |
| `under_water` | warning | completely under water | skipped |

Architect settlements are covered: building entities are matched to their plan, so their doors are checked at the
planned position and sill height, and the steps the building kit made for them (`door_drop`) are taken into
account. Roads, squares and fields are draped decoration and are not checked for support.

The validator works on a spatial hash grid of entity boxes: 16,000 entities validate in well under a second.
Dynamic (physics) entities are only checked for broken transforms, burial and water; physics settles the rest.

### Fixing

```json
{"method": "validate_world", "params": {"region": {"x": 0, "z": 0, "radius": 200}}}
{"method": "fix_world", "params": {"region": {"x": 0, "z": 0, "radius": 200}, "kinds": ["floating", "in_terrain"]}}
{"method": "fix_world", "params": {"issues": [{"id": 57, "kind": "intersecting", "other": 41}]}}
```

`fix_world` returns `{changed: [{id, kind, action, from, to}], skipped: [{id, kind, reason}], added: [plinth ids],
remaining}` where `remaining` counts the issues still found on the entities it looked at. `dry_run: true` works
the fixes out without applying them. Every change is an ordinary entity edit, so it can be undone with the editor's
history like any other.

## How it works

`src/placement.rs` holds the geometry (oriented boxes, ray and separating-axis tests), the rule table, the
`Scene` (entity boxes in a grid with ray casts against them and the terrain) and the placement solver.
`src/validate.rs` holds the checks and fixes. Both run against a `Ground` trait (height, normal, water), so they are
unit-tested on analytic terrain without the GPU; in the engine the ground is the real planet surface. Objects face
their local -Z (yaw 0 faces north) and stand along local +Y.
