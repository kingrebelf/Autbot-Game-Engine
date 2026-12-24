# Character Studio: people from a profile

Character Studio makes rigged, animated people in code, from a short JSON profile and no art files. You get a
whole person: body, face, eyes, teeth, tongue, lashes, brows, skin tone, hair, facial hair and clothes. It comes
with a humanoid skeleton, skin weights and 28 face blend shapes, written as one `.glb`, and moving with the engine's
library of 94 human clips fitted to that person's body, age and build.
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
| `create_character {profile? , preset?, seed?, name?, describe?, detail?, out?, spawn?}` | Makes the person, or finds them in the cache. Returns `name`, `model` (`character:<name>`), the `.glb` `path`, `hash`, the resolved `profile`, `stats` (vertices, triangles, milliseconds, texture sizes and kilobytes, UV islands, and `ms_steps` per stage) and with `spawn` the `entity`. |
| `character_presets` | The presets with their profiles, and every choice a profile can make: sliders, hair styles, garments, patterns, tones, colours, blend shape names. |
| `edit_character {id or name, changes}` | Merges `changes` into the profile and makes the person again. An ID edits one copy. A name updates all linked copies, even in unloaded cells, and the player if wearing it. The reply counts the entities in `updated`. Each keeps its position, clip and custom data. |
| `character_profile {id or name}` | The profile as it was given, and every value resolved. |
| `set_player_character {model: "character:<name>"}` | Uses a generated person (or a preset, e.g. `character:marcus`) as the player's body. |
| `set_population {mesh: "generated"}` | Residents wear generated people. They come from a pool of 48 chosen by sex, age band and skin band, all made at once on the first call (a few seconds) and cached. |

Generated files are kept in `characters/cache/<hash>.glb`, where the hash is taken from the resolved profile and
the generator version. Asking again for the same profile costs only a file check. `out` also copies the file to a
path of your choice. The cache can be deleted at any time, because every file is made again from its profile.
Entities made with `spawn` keep their profile in `data.character_profile`, so `edit_character` and
`character_profile` work on them after a scene is saved and loaded.

## Skin detail during play

Select a model in Studio and open **Look > Skin detail**. Each slider runs from 0 to 1.
Agents can use the same controls, for example

```
set_character_detail {id: 12, dirt: 0.7, sweat: 0.9, blood: 0.4, injury: 0.6}
set_character_detail {id: 12, blood: 0}
set_character_detail {id: 12}
```

Omitted values stay as they were. The last call reads all four. Dirt adds rough grime, sweat adds sheen,
blood adds wet spatters and injury adds bruising and abrasions. The marks follow the material's skin UVs
through poses and expressions. They need skin shading and usable UVs. They are cosmetic and do not set health.
Scenes keep the values in `data.character_detail`. Copies can share a GLB and have different marks.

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
| `hair` | `{style, color}` or a style name | Styles: bald, buzz, short, fade, bob, long, curly, afro, ponytail, bun. Men over 40 who are "bald" keep a horseshoe. All but bald and buzz are hair cards ([CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md)). |
| `facial_hair` | none, stubble, moustache, goatee, beard, or `{style, color}` | Stubble is painted on the skin and a cut-out layer of short hairs; the others are short cards over a shell. |
| `clothing` | list of `{garment, color, pattern, pattern_color}` | Garments: tshirt, shirt, jacket, coat, trousers, jeans, shorts, skirt, dress, shoes, boots, hat. Patterns: plain, stripes, check, denim, knit. One garment per slot (a dress takes the legs too; a coat and a jacket are both outerwear). Skirts, dresses, coats and hems are simulated near the camera. |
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
| Face | Carved eye sockets with eyelids around separate eyeballs (the lids close fully), a nose with nostrils, lips with a raised vermilion border, a philtrum, nasolabial folds and an upper-lid crease, a raised cheek arch over a softer pad, and a jaw that tapers from the masseter to the chin, a mouth slit with a cavity, ears with a concha, a helix rim and an antihelix. The neck has the two sternocleidomastoid tendons (stronger on lean and older people) and an Adam's apple on men. |
| Eyes | A sclera ball with a flat, slightly dished iris disc set behind a transparent cornea with a bulge (material `cornea`, alpha blended), so the iris sits back in the eye as it does in life. The eye has its own texture (`eye_albedo`): a sclera with fine veins that is pinker at the corners, iris fibres, crypts and a collarette in the iris colour, a dark limbal ring and a pupil. The skin texture adds the pink inner corner. A transparent curved strip along each lower lid catches the light. Both strips together add 150 vertices and 192 triangles and follow the blink. Lashes are alpha-cut cards with a strand texture (`lash_strands`). The eyeballs and corneas follow `eye_l` and `eye_r`. The lids, lashes and tear lines follow the head and facial expressions. |
| Mouth | 14 upper and 14 lower teeth on an arch, gums and a tongue. The lower teeth and the tongue move with `jaw_open` and the visemes. |
| Skin colour | Melanin, haemoglobin and carotene give the albedo. Fine mottling, redder lips, cheeks, nose and ears, darker skin under the eyes, freckles, age spots, knuckles and nails are painted per vertex and then baked into the skin's textures (below). The material is named `skin`, so the renderer's subsurface scattering (`skin_sss`) applies. |
| Skin textures | Each person gets their own baked maps, written into the `.glb` as JPEG images: `skin_albedo`, `skin_normal` (pores, grain, wrinkles and folds) and `skin_orm` (occlusion from the mesh's creases, pores and grooves in R, roughness in G: an oily T-zone, drier cheeks, wet lips and lid margins). The skin is unwrapped into one atlas with the most texels on the face: a front chart for the face, box charts for the rest of the head, and charts per limb for the body, packed tightly and padded so mip maps do not bleed. Sizes: crowd 512, standard 2048, hero 4096 (eyes 256, 512, 1024). They are cached with the mesh. |
| Wrinkles | Forehead lines, frown lines, crow's feet, lines under the eyes, the lid crease, nasolabial folds, lip lines and neck rings, as height in the normal map. They deepen with age (from about 22 to 80) and with `weathering`. |
| Hair, brows, beards | Hair cards (strips of alpha-tested quads with a generated strand texture whose colour comes from a melanin model, grey strands with age) grown from the scalp by style, clumped and curled, over a thin scalp shell with a hairline, sideburns and a nape; beards and moustaches are short cards over a shell, stubble a cut-out layer. Long hair carries pin weights for the simulation. Brows are shells, lashes cards. The materials (`hair`, `hair_cards`, `beard`, `beard_cards`, `beard_stubble`, `eyebrow`, `eyelash`) get the renderer's hair shading. See [CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md). |
| Clothes | Offset shells of the covered skin, in layer order (shirt, then trousers or a dress, then t-shirt, shoes, jacket, hat). Each layer stays outside the one beneath, and hems fold back onto that layer in the cloth's own colour, facing out of the opening. Necklines: a crew ring (t-shirt), a V that closes to a point (a shirt's short collar opening, a jacket's front to the breastbone), a scoop (a dress's bodice). The skin under clothes is removed; every garment edge lies over skin or a garment beneath. Skirts hang from the hips, a coat's tails from the hips to below the knees, open at the front. Simulated pieces carry `extras.cloth` and a `_CLOTH_PIN` attribute. Materials are `cloth_<kind>` (sheen) or `leather_<kind>`. |
| Skeleton | 59 bones in Unreal and Quaternius naming: root, pelvis, spine_01..03, neck_01, head, clavicle, upperarm, upperarm_twist_01, lowerarm, lowerarm_twist_01, hand, finger chains (thumb, index, middle, ring, pinky, three each), thigh, calf, foot and ball on each side, plus eye_l and eye_r. |
| Weights | Every vertex has at most four influences that sum to 1. Blends across the joints are smooth, with finger chains, a soft torso and limb blend, and Laplacian smoothing. The twist bones take part of the forearm's and the upper arm's roll. Each one has `extras.twist {driver, axis, fraction}` in the file, which the engine applies to any model with such extras. So a turned wrist twists along the forearm instead of pinching at the wrist (no candy-wrapper). |
| Blend shapes | 28: `blink_l`, `blink_r`, `blink`, `eyes_wide`, `eyes_narrow`, `brow_up`, `brow_down`, `brow_inner_up`, `smile`, `smile_left`, `frown`, `cheek_raise`, `sneer`, `jaw_open` and the cinematics visemes `PP FF TH DD kk CH SS nn RR aa E ih oh ou`. Teeth, tongue, lashes, brows and beards move with the skin. Other names work as aliases: `mbp`, `fv`, `th`, `ee`, `oo`, `brow_raise` and the like. Expression lines come with the shapes: `brow_up` creases the forehead, `frown` and `brow_down` the space between the brows, `smile` and `cheek_raise` bring crow's feet and deepen the nasolabial folds, `sneer` wrinkles the nose. They are baked into the shapes' normal deltas, so they cost nothing at run time and fade in with the weight. |
| Clips | None in the cached file: the engine gives every generated person its clip library when it loads the file (below). A copy written with `create_character {out}` carries a core set of 26 clips for other programs. |

![Face blend shapes: neutral, smile + cheek_raise, aa + brow_up + eyes_wide](images/charstudio_face.jpg)

![Kenji (orange cap) walks with the Xbot test model's walk retargeted through animation_source; Amara (red top) walks with her own generated clip](images/charstudio_walk.jpg)

## How they move

`asset.extras.autbot_character` in a file marks a generated person. When the engine loads one, it attaches the clip
library `assets/human/clips.bin` (629 KB for everybody; CC0, see `assets/human/LICENSES.md`), and fits each clip to
that person the first time it plays (0.2 ms, then 10 to 40 KB in memory):

- Bone directions are lined up with the library's, the hips move in proportion to the legs, and the feet are placed by
  two-bone IK: soles on the ground, and a planted foot goes back exactly as fast as the body goes forward.
- Cadence follows the length of the legs (a child takes shorter, quicker steps); a seat keeps its height whoever sits.
- Arms are pushed out just as far as the body needs, so a heavy person's hands do not go through the thighs.
- Age, weight, sex, `posture` and the seed give a steady personal way of moving: an old person takes short, low steps,
  stooped, with little arm swing; a heavy one stands and steps wider; everybody's stride, cadence and swing differ by a
  few per cent.

| Kind | Clips |
| --- | --- |
| Standing | `idle`, `idle_look`, `idle_shift`, `idle_fold_arms`, `idle_talk`, `idle_phone`, `idle_rail`, `idle_rail_call`, `idle_no`, `yes`, `idle_lantern`, `idle_torch`, `turn_left`, `turn_right` |
| On foot | `walk_slow`, `walk`, `walk_fast`, `walk_formal`, `walk_carry`, `jog`, `run`, `sprint`, `push`; `walk_*` and `run_*` with `fwd_left`, `fwd_right`, `left`, `right`, `back`, `back_left`, `back_right`; `crouch_idle`, `crouch_walk`, `crouch_left`, `crouch_right`, `crouch_back` |
| In the air, on the ground, in water | `jump`, `fall`, `land`, `land_soft`, `roll`, `climb_up`, `slide_start`, `slide`, `slide_exit`, `swim`, `swim_idle` |
| Sitting | `sit_enter`, `sit_idle`, `sit_talk`, `sit_exit`, `drive` |
| Doing | `interact`, `pickup`, `consume`, `fix_kneel`, `throw`, `open_chest`, `dance`, `farm_harvest`, `farm_plant`, `farm_water`, `chop_tree` |
| Fighting and falling | `punch_jab`, `punch_cross`, `punch_hook`, `aim`, `aim_up`, `aim_down`, `pistol_idle`, `pistol_shoot`, `pistol_reload`, `sword_*`, `shield_*`, `hit_chest`, `hit_head`, `knockback`, `death`, `get_up`, `zombie_*` |

`list_animations {id}` gives each clip's `speed`: the ground speed (m/s) at which this person's feet do not slide.
Loops start with the middle of the left foot's step at a quarter of the cycle, so walks and runs blend in step.
Clips of the same name in the file are replaced by the library's; other clips stay.

To look at them without the engine: `CLIPS=walk,run PEOPLE=adult,elder VIEW=90 SHEET=sheet.png cargo test --release
--bin autbot contact_sheet -- --ignored` draws a contact sheet.

## Close up

Ruth (hero detail) at about a metre, lit by a lamp, before and after the textures: the skin has pores, forehead and
under-eye lines, a lid crease and nasolabial folds from the normal map, and the eyes an iris with fibres behind the
cornea, a veined sclera and lashes. Three pairs, each before then after: front and three-quarter under a lamp, and
under the canopy in the morning, where the old eyes sat in round dark hollows.

![Ruth close up: before (left), with baked skin and eye textures (right)](images/charstudio_face_textures.jpg)

How the maps are made (`src/charstudio/human/uv.rs`, `bake.rs`): the skin is cut into charts (a front projection
for the face, six box projections for the rest of the head, and per-limb box charts for the body), smoothed, grown
into islands with an exact triangle-overlap test, turned to their smallest bounding box and packed into a skyline
with the scale found by bisection. The face gets about seven times the body's texel density. Seams duplicate
vertices, and the blend shapes follow. Each texel is rasterised in parallel bands: the vertex colour, then pores
(3D noise at 0.4 to 0.9 mm, denser on the nose and cheeks), grain and mottling, thread veins, the analytic wrinkles
in head space, occlusion from the mesh's concavity and roughness by region. Normals come from the height of
neighbouring texels of the same island. Islands are padded, unused texels are filled with the average of the
nearest skin (push-pull) so far mip levels stay skin coloured, and the maps are encoded as JPEG. The renderer
compresses them to BC7 and BC5 and streams them like any glTF texture.

## Numbers

These are from a release build on a 4-core machine (lavapipe, no GPU), with other work running at the same time.
Ruth, dressed:

| Detail | Vertices (all pieces) | Skin texture | Eye texture | Generation | `.glb` | Textures in the file | On the GPU (BC7/BC5, mips) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| crowd | about 26,000 | 512 | 256 | about 0.34 s | about 5.3 MB | about 0.2 MB | about 1 MB |
| standard | about 75,000 | 2048 | 512 | about 1.45 s | about 16 MB | about 2.6 MB | about 17 MB |
| hero | about 191,000 | 4096 | 1024 | about 3.9 s | about 39 MB | about 9.4 MB | about 68 MB |

The table was measured with short hair. Hair cards add most for long hair: a woman with long hair, a t-shirt, a
coat over a skirt and boots has 109,133 vertices and 163,189 triangles at standard detail (0.9 s inside a running
engine) and 38,153 vertices and 56,667 triangles at crowd detail (0.36 s).

On Windows MSVC, the median time to generate standard Ruth fell from 590 to 429 ms (16 uncached runs
per version). Including GLB encoding, it fell from 608 to 445 ms. The skin bake fell from 216 to 135 ms.
The generator now samples each grid node only in its owning block, reuses garment boundaries, packs
UVs by skyline runs while building morphs, and encodes skin textures in parallel JPEG strips at the same quality.
Use the ignored `generation_times` test for a breakdown on your machine. A cache hit skips all these stages.
Generation runs on its own thread pool (`charstudio`),
never on rayon's global pool, which the frame uses. Population uses the crowd detail and a pre-made pool, so play
does not stall on it.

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
- Skin in shade lets no light through and gets no red lift from the far tail of a soft shadow; an ear against the sun
  still glows; the shaders weigh it the same way (`pbr::skin_transmission`, `skin_diffuse`).
- A bob has 700 to 800 cards with more than 380 tips beside the face; hair cards carry occlusion (roots darker than
  tips, the engine loads it); a cardigan lies under 8.5 mm off the body over the shoulders and stays outside it.
- Skin stays skin-coloured (hue 5 to 42 degrees) for every tone under a woodland's light as the GI probes compute it, at the same brightness as before; the old probe light reproduces the green cast.
- Height, weight, leg length, age and sex move the body the way they say.
- The skin's UVs lie in [0, 1]; no two face triangles share a texel, and at most 0.1% of all texels overlap; the atlas is at least 45% filled; the face gets more than three times the mean texel density.
- Textures have their sizes per detail (crowd 512, standard 2048, hero 4096; eyes 256, 512, 1024), and the same seed gives byte-identical images.
- Wrinkles deepen with age: the deepest groove over the forehead, eyes and cheeks grows from 22 to 45 to 78 years, and is more than twice as deep at 78 as at 22.
- The eyes have their parts (sclera, iris disc behind the cornea, pupil, cornea, lash cards with UVs), and the lids close fully with `blink`.
- Ruth, Marcus, Lena and Maya have clear sight lines from the inset pupil and less than 0.1 mm between
  the upper and lower lid curves at three points per eye with a full blink.
- Expression shapes bring their lines: `brow_up` bends the forehead's normals into lines, and `brow_up`, `smile` and `frown` carry normal deltas on the skin.
- The same seed gives byte-identical files.
- Editing a character by name updates linked copies and preserves their positions, animation clips and custom data.
- Each copy keeps its own skin detail settings across saves. The tool rejects values outside the range 0 to 1.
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

## Close up in the woods: the neck, hair and shoulders

Ruth at 1 m (lavapipe, `medium`, 9:30 under the canopy; below, black hair at noon in the open), before (left) and
after (right):

![Ruth's neck and chin without the orange glow, a finer bob, black hair that stays dark](images/charstudio_polish.jpg)

- **The red-orange smear on the neck** was the skin's shading, not its texture (the baked albedo around the neck
  is clean). In shade under hair, a chin or a collar, three skin terms added red light: the reddened shadow edge
  (`skin_diffuse` raises the sun's visibility to a power, which lifted the faint tail of soft shadows from 0.05 to
  0.3 in red), the screen-space curvature that sets how far the red wraps (constant over a triangle, reading 100/m
  and more on the long triangles of a simplified neck: now capped at 35/m, an ear's), and light through thin skin
  (the shadow map's gap counted the air under a collar or hair cards as skin: now only faces turned from the sun,
  and the gap is taken to the nearest occluder of the map's texels). The edge's red now stays in the penumbra.
- **Hair** carries its occlusion per vertex (see [CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md)); black hair's crown at noon
  went from a luminance of 0.135 to 0.065 (the cream cardigan beside it: 0.48).
- **Shoulders**: a jacket or cardigan is 9.5 mm off the body (was 13), and two thirds of that over the shoulders and
  upper arms; Ruth's cardigan averages 4.7 mm over the shoulders and 7.6 mm over the chest (both were about 10).
- **The cardigan under the canopy** is still a little yellow-green: measured on its lit side, its green-to-red ratio
  is 1.32 to 1.35 against 0.92 in open sun (the cloth's own 0.91). That is the probes' light bounced off leaves and
  grass (the doubled bounce of the old cast is gone since the fix above), so it was left as it is.

## Limits and what comes next

- **Face** uses procedural forms. The tear line uses the cornea material and follows the lower lid.
  It does not simulate fluid. Skin detail uses the UV atlas, so marks can break at chart seams.
- **Cloth and hair** are simulated on a coarse proxy (XPBD with body capsules, [CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md));
  hair is cards, not strands, and the cards cast solid shadows.
- **Speed:** see Numbers; the standard detail is well above the 0.2 s target.
- **Skin shading on coarse triangles:** the curvature that sets the skin's red wrap is still estimated per triangle
  on screen, so it is capped rather than smooth; under some lights the neck's large triangles can still show faint
  facets. A curvature baked per vertex would fix it.
- **The back of the neck** has a thin fin of skin about 2.5 cm long at the height where the meshing grid changes
  density (seen in profile, above the collar); it is not fixed yet.
