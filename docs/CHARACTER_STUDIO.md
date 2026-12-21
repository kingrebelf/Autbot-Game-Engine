# Character Studio: people from a profile

Character Studio makes rigged, animated people in code, from a short JSON profile and no art files. You get a
whole person: body, face, eyes, teeth, tongue, lashes, brows, skin tone, hair, facial hair and clothes. It comes
with a humanoid skeleton, skin weights, 28 face blend shapes and idle, walk and run clips, written as one `.glb`.
The same profile always gives the same person, and anything the profile leaves out is drawn from its seed. One
call can make a crowd of different people.

![Eight of the presets' people, from Maya (8) to Walter (84), in the engine](images/charstudio_lineup.jpg)

The file is an ordinary glTF model, so everything that works on models works on these people:
`set_player_character`, `spawn_entity`, clips, animation graphs, `foot_ik`, IK targets, `animation_source`
retargeting, `set_morph_weights`, GPU skinning and crowds. Clips made for other humanoids (Mixamo, UE5, Quaternius)
retarget onto them. The bones follow the Unreal and Quaternius names, so `humanoid_map` detects them.

## Quick start

```
create_character {preset: "ruth", spawn: {position: [0, 0, 5]}}
create_character {seed: 7, spawn: {position: [2, 0, 5], animation: "walk"}}
create_character {describe: "a tall weathered old man with a grey beard in a jacket and jeans", name: "Frank"}
set_player_character {model: "character:frank"}
edit_character {name: "frank", changes: {age: 45, hair: {color: "black"}}}
set_morph_weights {id: 12, weights: {"smile": 1, "blink": 0.5}}
set_population {mesh: "generated"}
```

| Tool | What it does |
| --- | --- |
| `create_character {profile? , preset?, seed?, name?, describe?, detail?, out?, spawn?}` | Makes the person, or finds them in the cache. Returns `name`, `model` (`character:<name>`), the `.glb` `path`, `hash`, the resolved `profile`, `stats` (vertices, triangles, milliseconds) and with `spawn` the `entity`. |
| `character_presets` | The presets with their profiles, and every choice a profile can make: sliders, hair styles, garments, patterns, tones, colours, blend shape names. |
| `edit_character {id or name, changes}` | Merges `changes` into the profile and makes the person again. An entity gets the new body in place and keeps its clip. A named character is changed in the registry, and the player too if the player wears it. |
| `character_profile {id or name}` | The profile as it was given, and every value resolved. |
| `set_player_character {model: "character:<name>"}` | Uses a generated person (or a preset, e.g. `character:marcus`) as the player's body. |
| `set_population {mesh: "generated"}` | Residents wear generated people. They come from a pool of 48 chosen by sex, age band and skin band, all made at once on the first call (a few seconds) and cached. |

Generated files are kept in `characters/cache/<hash>.glb`, where the hash is taken from the resolved profile and
the generator version. Asking again for the same profile costs only a file check. `out` also copies the file to a
path of your choice. The cache can be deleted at any time, because every file is made again from its profile.
Entities made with `spawn` keep their profile in `data.character_profile`, so `edit_character` and
`character_profile` work on them after a scene is saved and loaded.

## The profile

Every field is optional. `{}` is refused, so give at least a seed, a preset or one field.

```json
{
  "name": "Ruth", "seed": 72,
  "preset": "ruth",
  "describe": "a warm, weathered woman of 72 with a grey bob",
  "sex": 0.0, "age": 72, "height": 1.6, "weight": 0.58, "muscle": 0.15, "posture": 0.45,
  "body": {"shoulder_width": 0, "hip_width": 0.2, "leg_length": 0, "arm_length": 0, "head_size": 0,
           "neck_length": 0, "torso_length": 0, "chest": 0},
  "face": {"jaw_width": 0, "chin": 0, "cheekbones": 0.3, "nose_length": 0, "nose_width": 0, "nose_bridge": 0,
           "eye_size": 0, "eye_spacing": 0, "eye_tilt": 0, "brow": 0, "lip_fullness": -0.3, "lip_width": 0,
           "ear_size": 0, "forehead": 0},
  "skin": {"tone": "fair", "melanin": 0.1, "redness": 0.6, "freckles": 0, "weathering": 0.85, "roughness": 0.5},
  "eyes": {"color": "blue"},
  "hair": {"style": "bob", "color": "grey"},
  "facial_hair": "none",
  "clothing": [{"garment": "dress", "color": "navy"}, {"garment": "jacket", "color": "cream", "pattern": "knit"},
               {"garment": "shoes", "color": "brown"}],
  "detail": "standard"
}
```

| Field | Values | Notes |
| --- | --- | --- |
| `preset` | ruth, marcus, lena, hector, amara, kenji, maya, walter, officer | The starting point. The profile's own fields go over it (objects merge key by key). |
| `seed` | whole number | Draws everything left out. Without a seed, the name is hashed. |
| `describe` | text | Keywords set fields: woman or man, ages ("in his fifties", "elderly", "child", "teen"), tall or short, heavy or thin, muscular, stooped, weathered, freckled, tones, hair styles and colours, beard, moustache, stubble, eye colours, garments. Numbers written in the profile win over words. |
| `sex` | 0 (female) to 1 (male), or `"female"`/`"male"` | In between blends the proportions. |
| `age` | 2 to 100 | Drives the head-to-body ratio and the proportions of the limbs, the default height, fat placement, posture, skin weathering, greying and the eyes. |
| `height` | 0.8 to 2.3 m | Default from sex and age, with a seeded spread. |
| `weight`, `muscle` | 0 to 1 | 0.5 weight is average. Fat goes to the belly, hips, chin and limbs, muscle to the shoulders, chest and arms. |
| `posture` | 0 upright to 1 stooped | Bends the spine and neck forward in the rest pose and in the clips. |
| `body.*` | -1 to 1 | Proportions: shoulder_width, hip_width, leg_length, arm_length, head_size, neck_length, torso_length, chest. |
| `face.*` | -1 to 1 | jaw_width, chin, cheekbones, nose_length, nose_width, nose_bridge, eye_size, eye_spacing, eye_tilt, brow, lip_fullness, lip_width, ear_size, forehead. |
| `skin.tone` | pale, fair, light, medium, olive, tan, brown, dark, deep | Or set `melanin` and `redness` (0..1) yourself. |
| `skin.freckles`, `skin.weathering`, `skin.roughness` | 0 to 1 | Weathering adds age spots, wrinkle lines and redness. |
| `eyes.color` | a colour name or `[r, g, b]` | Iris colour; the pupil, limbal ring and fibres are added. |
| `hair` | `{style, color}` or a style name | Styles: bald, buzz, short, bob, long, ponytail. Men over 40 who are "bald" keep a horseshoe. |
| `facial_hair` | none, stubble, moustache, goatee, beard, or `{style, color}` | Stubble is painted on the skin; the others are shells. |
| `clothing` | list of `{garment, color, pattern, pattern_color}` | Garments: tshirt, shirt, jacket, trousers, jeans, shorts, dress, shoes, boots, hat. Patterns: plain, stripes, check, denim, knit. One garment per slot (a dress takes the legs too). |
| `detail` | crowd, standard, hero | Mesh density. See the numbers below. |

Colours are names from `character_presets` (black, dark_brown, brown, auburn, red, ginger, blonde, platinum, grey,
white, blue, green, hazel, amber, navy, charcoal, khaki, olive_drab, burgundy, cream, sky, denim, tan_leather,
yellow, pink, purple, orange) or linear `[r, g, b]` in 0..1.

Errors say what is wrong and suggest a fix: `profile: unknown field 'agee' (did you mean 'age'?)`, `age (years)
must be from 2 to 100 (got 300)`, `clothing: jeans and dress cover the same part of the body; keep one`,
`unknown preset 'rut' (did you mean 'ruth'?)`.

### Examples

```json
{"preset": "ruth"}
{"name": "Ruth", "age": 72, "sex": "female", "skin": {"tone": "fair", "weathering": 0.85}, "posture": 0.45, "hair": {"style": "bob", "color": "grey"}}
{"describe": "a heavy-set bald man in his fifties with a full grey beard, striped shirt and trousers"}
{"seed": 2024, "age": 9}
{"preset": "officer", "skin": {"tone": "deep"}, "sex": "female", "hair": {"style": "ponytail"}}
```

## What is in the file

| Part | How it is made |
| --- | --- |
| Body | A signed distance field of about 200 blended shapes: an elliptical torso loft, round cones for the limbs, ellipsoids for the muscles and fat, a palm and jointed fingers and thumbs, feet, and a sculpted head. It is meshed by surface nets on a graded grid (fine at the face and hands), pulled onto the surface and simplified (meshoptimizer), with the face kept at full density. The result is one closed skin. |
| Face | Carved eye sockets with eyelids around separate eyeballs, a nose with nostrils, lips, a mouth slit with a cavity, ears with a concha. |
| Eyes | A sclera and iris sphere with a pupil, a limbal ring and iris fibres, under a transparent cornea with a bulge (material `cornea`, alpha blended). They are skinned to the bones `eye_l` and `eye_r`. |
| Mouth | 14 upper and 14 lower teeth on an arch, gums and a tongue. The lower teeth and the tongue move with `jaw_open` and the visemes. |
| Skin colour | Melanin and haemoglobin give the albedo. Fine mottling, redder lips, cheeks, nose and ears, darker skin under the eyes, wrinkle lines with weathering, freckles, age spots, knuckles and nails are painted in the vertex colours. The material is named `skin`, so the renderer's subsurface scattering (`skin_sss`) applies. |
| Hair, brows, beards | Shells offset from the skin with a hairline, sideburns and a nape. Bob and long hair add curtains, and the ponytail adds a tail. The materials are named `hair`, `eyebrow`, `eyelash` and `beard`, so the renderer's hair shading applies. Lashes are cards. |
| Clothes | Offset shells of the covered skin, in layer order (shirt, then trousers or a dress, then t-shirt, shoes, jacket, hat). Each layer stays outside the one beneath, and hems fold back onto that layer in the cloth's own colour, facing out of the opening. Necklines: a crew ring (t-shirt), a V that closes to a point (a shirt's short collar opening, a jacket's front to the breastbone), a scoop (a dress's bodice). The skin under clothes is removed; every garment edge lies over skin or a garment beneath. Materials are `cloth_<kind>` (sheen) or `leather_<kind>`. |
| Skeleton | 59 bones in Unreal and Quaternius naming: root, pelvis, spine_01..03, neck_01, head, clavicle, upperarm, upperarm_twist_01, lowerarm, lowerarm_twist_01, hand, finger chains (thumb, index, middle, ring, pinky, three each), thigh, calf, foot and ball on each side, plus eye_l and eye_r. |
| Weights | Every vertex has at most four influences that sum to 1. Blends across the joints are smooth, with finger chains, a soft torso and limb blend, and Laplacian smoothing. The twist bones take part of the forearm's and the upper arm's roll. Each one has `extras.twist {driver, axis, fraction}` in the file, which the engine applies to any model with such extras. So a turned wrist twists along the forearm instead of pinching at the wrist (no candy-wrapper). |
| Blend shapes | 28: `blink_l`, `blink_r`, `blink`, `eyes_wide`, `eyes_narrow`, `brow_up`, `brow_down`, `brow_inner_up`, `smile`, `smile_left`, `frown`, `cheek_raise`, `sneer`, `jaw_open` and the cinematics visemes `PP FF TH DD kk CH SS nn RR aa E ih oh ou`. Teeth, tongue, lashes, brows and beards move with the skin. Other names work as aliases: `mbp`, `fv`, `th`, `ee`, `oo`, `brow_raise` and the like. |
| Clips | `idle` (8 s, breathing and weight shifts), `walk` (about 1.1 s a cycle) and `run`, made for the body's own proportions and posture. |

![Face blend shapes: neutral, smile + cheek_raise, aa + brow_up + eyes_wide](images/charstudio_face.jpg)

![Kenji (orange cap) walks with the Xbot test model's walk retargeted through animation_source; Amara (red top) walks with her own generated clip](images/charstudio_walk.jpg)

## Numbers

These are from a release build on a 4-core machine with no other load. The people are dressed adults.

| Detail | Vertices (all pieces) | Triangles | Body skin vertices | Generation |
| --- | --- | --- | --- | --- |
| crowd | about 24,000 | about 39,000 | about 13,000 | about 0.2 s |
| standard | about 75,000 | about 120,000 | about 48,000 | about 0.7 s (0.6 to 1.2 s inside a running engine) |
| hero | about 220,000 | about 340,000 | about 135,000 | about 1.8 s |

A cache hit takes about a millisecond. The target was under 200 ms per person: the crowd detail reaches it, and the
standard and hero details do not yet. Most of the time goes into evaluating the distance field near the surface
and into simplifying the mesh. The `.glb` is about 5 MB at crowd detail and 16 MB at standard, most of it the
blend shape deltas.

## Tests

`cargo test --release --bin autbot charstudio` runs these checks:

- The skin is closed (open edges under 0.2%) and within the vertex budget.
- Every vertex's weights sum to 1, with at most four.
- The skeleton is detected as an Unreal humanoid with arms and legs.
- The adult's walk retargets onto a child with no NaNs in the poses or the skinned vertices.
- The twist bones take half a roll and ignore a swing.
- Every blend shape and viseme name, and the aliases, are present.
- Clothes stay outside the body, and the jacket stays over the shirt.
- A V-neck narrows as it goes down and is closed below its point; no garment edge lies over a hole in the skin; rolled hems are not darker than their cloth.
- Skin stays skin-coloured (hue 5 to 42 degrees) for every tone under a woodland's light as the GI probes compute it, at the same brightness as before; the old probe light reproduces the green cast.
- Height, weight, leg length, age and sex move the body the way they say.
- The same seed gives byte-identical files.
- Bad profiles give helpful errors.

## In the woods

Under trees most of the light on a person is bounced light: with ray-traced global illumination it comes from the
probes (docs/RENDERING.md), which see leaves and grass. `gi_bounce` (default 2) used to double that bounce
together with its colour, which turned skin and pale clothes grey-green in the spawn forest. The part above 1 is
now added as grey light at the same brightness (the forest is as bright as before, the cast is halved), and skin
albedo has the blue absorption of carotene and the dermis that every real skin has, so fair skin is warm, not
pink-grey. Before (left) and after (right), Ruth under the spawn's canopy at 9:30 (lavapipe, `medium`, GI on); the
lower row is her neckline, where the dark outline and the navy band of the dress are gone:

![Ruth under the canopy before (left: green, dark neckline) and after the fixes (right)](images/charstudio_canopy.jpg)

## Limits and what comes next

- **Look:** the people read as people at street distance and in a line-up. Close up, faces are smooth and
  clay-like: there are no pores, normal maps or wrinkle maps, skin detail is vertex colour only, and hair is a shell
  rather than strands. They are not photoreal yet.
- **No cloth simulation:** clothes are skinned shells that move with the body, and skirts and long hair are rigid
  with their bones. Next: a cloth solver on the shells (the engine's soft-body solver is a starting point).
- **No strand hair:** next are hair cards or strands grown from the shells, with the renderer's hair shading.
- **No wrinkle maps or dynamic detail:** next are expression wrinkle maps driven by the blend shapes, and sweat,
  dirt, blood and injury layers.
- **No textures:** everything is vertex colour. Baked albedo, normal and roughness maps would let the crowd detail
  look like the hero detail.
- **Speed:** the standard detail takes about 0.7 s (the target was 0.2 s). Population uses the crowd detail and a
  pre-made pool, so play does not stall on it.
- `edit_character` on a named character does not change entities already spawned from it. Pass their `id`.
