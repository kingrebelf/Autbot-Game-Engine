# Character Studio: people from a profile

Character Studio makes rigged, animated people from a short JSON profile. You get a whole person: body, face, eyes,
teeth, tongue, lashes, brows, skin, hair, facial hair and clothes. It comes with a humanoid skeleton, skin weights
and 28 face blend shapes, written as one `.glb`, and moving with the engine's library of 97 human clips fitted to that
person's body, age and build. The shapes come from measured people (MakeHuman's CC0 targets) and the skin, hair and
cloth from photographs, all packed in the engine: nothing to download, nothing to make by hand.
The same profile always gives the same person, and anything the profile leaves out is drawn from its seed. One
call can make a crowd of different people.

![The nine presets, from Maya (8) to Walter (84), in the engine](images/charstudio_lineup.jpg)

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
| `create_character {profile? , preset?, seed?, name?, describe?, detail?, out?, spawn?}` | Makes the person, or finds them in the cache. Returns `name`, `model` (`character:<name>`), the `.glb` `path`, `hash`, the resolved `profile`, `stats` (vertices, triangles, milliseconds, pictures used, and `ms_steps` per stage) and with `spawn` the `entity`. |
| `character_presets` | The presets with their profiles, and every choice a profile can make: sliders, hair styles, garments, patterns, tones, colours, blend shape names. |
| `edit_character {id or name, changes}` | Merges `changes` into the profile and makes the person again. An ID edits one copy. A name updates all linked copies, even in unloaded cells, and the player if wearing it. The reply counts the entities in `updated`. Each keeps its position, clip and custom data. |
| `character_profile {id or name}` | The profile as it was given, and every value resolved. |
| `set_player_character {model: "character:<name>"}` | Uses a generated person (or a preset, e.g. `character:marcus`) as the player's body. |
| `set_population {mesh: "generated"}` | Residents wear generated people. They come from a pool of 48 chosen by sex, age band and skin band, all made at once on the first call and cached. |

**Many people from one body.** An entity's `data.dye` gives a copy of a generated person other colours of clothes and hair, and
another print on the shirt, for no memory at all: a number below 2^20 whose lowest two bits say what may change (1 hair only, 2 clothes
too, 3 clothes in the colours of the time before bought dyes) and whose other bits pick the colours. `{"dye": 402}` and `{"dye": 806}`
are two differently dressed copies; 0 or nothing leaves the model's own colours. Leather keeps its colour. Residents get
theirs by themselves, and uniforms keep their colours.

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
  "clothing": [{"garment": "dress", "color": "navy"}, {"garment": "cardigan", "color": "oatmeal"},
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
| `skin.freckles`, `skin.weathering`, `skin.roughness` | 0 to 1 | Weathering makes the skin look older than the person is (up to about twenty years) or younger. |
| `ancestry` | european, african, asian, or shares such as `{"asian": 0.5, "african": 0.5}` | Whose faces the person takes after. Left out, it is drawn from the seed and the skin tone. |
| `eyes.color` | a colour name or `[r, g, b]` | Iris colour; the pupil, limbal ring and fibres are added. |
| `hair` | `{style, color}` or a style name | Styles: bald, buzz, short, fade, bob, long, curly, afro, ponytail, bun. "bald" is a shaved head. All are grown as ribbons of strands ([CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md)). |
| `facial_hair` | none, stubble, moustache, goatee, beard, or `{style, color}` | Hairs grown on the skin; they move with the mouth. |
| `clothing` | list of `{garment, color, pattern, pattern_color, fabric}` | Tops: tshirt, polo, shirt, blouse, chemise. Over them: sweater, turtleneck, hoodie, cardigan, waistcoat. Outside: jacket, coat, suit, vest, frock_coat, tech_jacket. Legs: trousers, chinos, jeans, joggers, shorts, leggings, overalls, skirt, hose, breeches. In one: dress, gown, tunic, robe, kimono. Feet: shoes, boots, sandals. Heads: hat, cap, beanie, flat_cap, straw_hat, bowler, top_hat, bonnet, coif, headscarf, hardhat, police_cap. And tie, scarf, belt, bag, apron, shawl, cloak. Patterns: plain, stripes, check, tartan, pinstripe, herringbone, windowpane, breton, dots, floral, fairisle, marl, camo, and those with a place on the garment: print (a word, number or picture on the chest, drawn from the seed), chest_band, contrast_sleeves, colour_block (shoulders of another colour), side_stripes (sleeves, or the outside of trousers), tipped (lines round cuffs and hem), and quilted (sewn through in rows); `pattern_color` is their second colour, and a garment given a colour without a pattern is plain (denim and knit still work and choose the fabric). Fabrics: cotton, twill, denim, jersey, knit, wool, leather, satin, corduroy, linen, suede; each garment has its usual one. One garment per slot (a dress takes the top and the legs too; a tunic or robe goes over hose). A top and something for the legs are always filled in when the list leaves them out: nobody goes unclothed, whatever their age. Skirts, dresses, coats and cloaks are simulated near the camera. |
| `cold` | true or false | Something warm over what they wear by themselves: a cloak before 1830, a coat after. |
| `year` | number (below 0: BC), or prehistoric, ancient, roman, viking, medieval, renaissance, tudor, colonial, georgian, regency, victorian, edwardian, futuristic | When the person lives (default 2025). Without `clothing` it decides what they wear; with it, it decides the cut (trousers of 1930 are wide and high, a gown of 1860 has a wide skirt). `describe` understands "1920s", "victorian" and so on. |
| `region` | europe, east_asia, middle_east, africa, americas | Changes what is worn between about 1500 BC and 1900 (default europe). |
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
| Body | MakeHuman's base mesh, moved by a weighted sum of its measured shape targets: sex, age (baby, child, young, old), ancestry, muscle and weight first, then stature, then the profile's sliders, then a set of small differences of the skull, brows, eyes, nose, mouth, ears and jaw that only the seed knows. No two seeds share a face. The mesh has no genitals. |
| Clothing | Cut, sewn and hung for each person (`garments.rs`). A pattern (`tailor.rs`: neckline, sleeve and hem lengths, ease, flare, openings) is cut out of the body's own surface (`cut.rs`), then a short cloth simulation (`drape.rs`) hangs it on the person standing at ease, over what they already wear: sleeves gather at the elbow, trousers break over the shoes, a shirt hangs from the chest and the belly. Then come edges with thickness, collars, lapels, plackets, buttons, pockets, belts (`trim.rs`). Shoes and caps are packed models; other hats are in `hats.rs`. What a garment covers is taken off the skin and off the garments under it. All skins also have plain grey underwear painted into the picture itself, so a fast pose or a mistake never shows bare skin there. Shoes and boots are fitted models; their soles and laces are made for each pair (`soles.rs`), and sandals altogether (`sandals.rs`). |
| Cloth up close | Seams, stitching, pocket outlines, ribbing, creases and wear are painted in code once per kind of garment (`fabric.rs`, pictures `cut_*` with their relief). Threads, stitches, leather grain and woven or printed patterns are made in the shader (`entity.wgsl` `cloth_close`) from four numbers in the material's `extras.stuff`; they fade out as a pixel grows to the size of a thread. Crumples, wear and uneven dye between the painted folds and the threads come from the same function and last to about fifteen metres. Materials are `cloth_<kind>` or `leather_<kind>`; simulated pieces carry `extras.cloth` and a `_CLOTH_PIN` attribute. |
| Skin | One of eighteen photographed skins (young, middle-aged, old; three ancestries; two sexes) with the studio's light and shadow taken out, tinted to the tone that melanin and blood give, with lips, cheeks and nose a little redder. A normal map of the same person's wrinkles. Close up (within 14 m, pores within 5 m) the shader adds what a photograph of this size cannot hold, from four maps shared by everybody (`tools/human/skin_maps.py`): pores and furrows with their own grain on nose, cheek, forehead, lips and hands, oil in the middle of the face, blood in cheeks, nose, ears and knuckles, a shaved beard's shadow, age spots. The file's `AUTBOT_skin {melanin, age, weathering, redness, beard, oil, own}` says how much of each. Occlusion of the nostrils, sockets, ears and lips is in the vertices (`_OCCLUSION`). |
| Eyes | One surface: the white, and the cornea's bulge over an iris of 11.7 mm painted in the eye colour. The shader (`AUTBOT_eye`) puts the iris 2.4 mm behind the cornea with refraction, so it lies deep from the side, and lights the cornea and the tear film. The lids' shade on the ball is worked out per person, and the upper lids rest over the top of the iris. The eyes follow `eye_l` and `eye_r`. Lashes and brows are cut-out strips on the skin and follow the lids and the forehead. |
| Mouth | Upper and lower teeth with gums, and a tongue that lies on the floor of the mouth. The lower teeth and the tongue follow `jaw_open` and the visemes. |
| Hands | MakeHuman's own nail plates (`nails.rs`; the faces are found by `tools/human/nails.py`) are drawn as horn over a pink bed, except on people in a crowd. |
| Hair | Ten styles, grown for each person as hundreds of narrow ribbons of strands inside a natural hairline, held clear of the skull and of collars, and pressed under a hat. Long hair, bobs and ponytails are simulated. Beards, brows, lashes and stubble are single hairs, a few to a ribbon. See [CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md). |
| Skeleton | 59 bones in Unreal and Quaternius naming: root, pelvis, spine_01..03, neck_01, head, clavicle, upperarm, upperarm_twist_01, lowerarm, lowerarm_twist_01, hand, finger chains (thumb, index, middle, ring, pinky, three each), thigh, calf, foot and ball on each side, plus eye_l and eye_r. |
| Weights | MakeHuman's weights for a game skeleton, at most four influences per vertex. The twist bones take part of the forearm's and the upper arm's roll. Each one has `extras.twist {driver, axis, fraction}` in the file, which the engine applies to any model with such extras. So a turned wrist twists along the forearm instead of pinching at the wrist. Clothes and hair take the weights of the skin they are bound to. |
| Blend shapes | 28: `blink_l`, `blink_r`, `blink`, `eyes_wide`, `eyes_narrow`, `brow_up`, `brow_down`, `brow_inner_up`, `smile`, `smile_left`, `frown`, `cheek_raise`, `sneer`, `jaw_open` and the cinematics visemes `PP FF TH DD kk CH SS nn RR aa E ih oh ou`. Teeth, tongue, lashes, brows and beards move with the skin. Other names work as aliases: `mbp`, `fv`, `th`, `ee`, `oo`, `brow_raise` and the like. The shapes are combinations of MakeHuman's expression units, with normal deltas. |
| Pictures | None in the cached file either: it names them (`human:skin_old_caucasian_female`, `human:eye|0.1,0.2,0.3`) and the engine makes each one once, however many people wear it. A copy written with `create_character {out}` holds real pictures, so it opens in Blender and other programs. |
| Clips | None in the cached file: the engine gives every generated person its clip library when it loads the file (below). A copy written with `create_character {out}` carries a core set of 26 clips for other programs. |

![Lena and Ruth close up](images/charstudio_face.jpg)

![Lena, Walter (84) and an officer walking, two moments of a step each](images/charstudio_walk.jpg)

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

- Standing and walking are our own, since the recordings are of a fighter (crouched, head down, arms out): people stand
  upright with the weight on one leg, turned a little away, feet a little turned out, fingers curled, no two arms alike.
  Everybody has a habit of their own in `idle` and the clips made from it: arms hanging, a hand or both in the pockets of
  the coat or the trousers (if they wear any), on the hip, a thumb in the belt, one hand round
  the other arm, clasped in front or behind the back. They walk heel first over a straight leg, the hips drop and turn, the arms swing against the legs. Talking, phoning and
  carrying take the recording's arms on that body.

| Kind | Clips |
| --- | --- |
| Standing | `idle`, `idle_look`, `idle_shift`, `idle_hip` (a hand on the hip), `idle_clasp` and `idle_back` (hands held in front or behind), `idle_fold_arms`, `idle_talk`, `idle_phone`, `idle_rail`, `idle_rail_call`, `idle_no`, `yes`, `idle_lantern`, `idle_torch`, `turn_left`, `turn_right` |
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

## Life in a face

People near the camera live without being told to (setting `character_life`, on; `character_life_distance`, 25 m). It is
worked out each frame from who somebody is and the time (src/charlife/), over the clip and before anything set by hand:
`set_morph_weights`, cutscenes, `set_ik_target` and interactions win.

- **Eyes.** A blink every 2 to 6 seconds (a quarter of a second, one in seven double, often one with a long look aside).
  The gaze leaps from one thing to the next and is never quite still; the head follows a little later, and only for
  part of the way. The lids go up and down with the eyes.
- **What they look at.** Whoever they talk with (a listener nearly always, a speaker looks away to think), the way they
  walk and the ground some steps on, other people, and the player who comes within 4.5 m or stands in front of them.
- **Talk.** Two people who face each other within 2.8 m, one of them with a talking clip (`idle_talk`, `sit_talk`),
  take turns: one moves the mouth, the brows and the head in phrases, the other nods, smiles and listens. Somebody on
  the phone (`idle_phone`) talks and listens too. An entity named as `entity` or `speaker` of `play_dialogue` speaks
  while the line lasts, whatever clip it plays.
- **Body.** Breath in chest and shoulders, deeper and faster after a run; a little sway of the trunk and head.
- **Mood.** A resting expression of their own from the entity's id, and now and then something that passes over the face.

Expressions, speech and breath reach to half the distance, blinks and looks to all of it; people out of view further
than 8 m away are left alone. `sim life` in the performance report is what it costs.

## Things in their hands

`data.carry` of an entity lists what a person has with them: `umbrella`, `shopping_bag`, `briefcase`, `basket`, `handbag`,
`parcel`, `cup`, `phone` (looked at), `call` (a phone at the ear), `shoulder_bag`, `backpack`.

    spawn_entity {mesh: "characters/cache/....glb", position: [0, 0, 0], animation: "walk", data: {carry: ["umbrella#b02020", "backpack"]}}

After a clip is sampled, the arm that holds something is put where such a thing is held, whatever the legs do, so every clip
works with every thing (`src/carry/`). Two hands hold two things; what finds no free hand is left out. Changing the list takes
things out and puts them away by degrees. Colours are the owner's own, or `name#rrggbb`. Backpacks and the straps of
shoulder bags are made to measure for each body and its clothes. Head and eyes go to a phone that is looked at, and whoever makes a
call talks and listens. It works on any humanoid with the bone names of the generated ones.

## Numbers

From a release build on a 4-core cloud machine without a GPU, one person from a seed, dressed (`generation_times`;
the range is a repeated run with other work on the machine):

| Detail | Vertices (all pieces) | Triangles | Generation | `.glb` |
| --- | --- | --- | --- | --- |
| crowd | 8,500 to 10,800 | 13,000 to 15,500 | 0.3 to 0.6 s | 1.4 MB |
| standard | 40,000 to 60,000 | 70,000 to 100,000 | 1 to 2.5 s | 6 to 9 MB |
| hero | 90,000 to 150,000 | 170,000 to 260,000 | 3 to 8 s | 13 to 20 MB |

The previous generator needed 26,000, 75,000 and 191,000 vertices, 0.34, 1.45 and 3.9 s, and 5, 16 and 39 MB for the
same three. Hats, beards, long hair and layers add up to 5,000 vertices at crowd and standard detail. A crowd person keeps
all the vertices of the lids and lips, so faces in a crowd still blink and talk.

Skin pictures are shared: everybody uses one of eighteen skins, so a hundred residents hold at most eighteen in
memory, not a hundred. The packed people data (`assets/human/people.bin`) is 27.6 MB and is part of the program, so a
game made with `package_game` needs no extra files.

Generation runs on its own thread pool (`charstudio`), never on rayon's global pool, which the frame uses.
Population uses the crowd detail and a pre-made pool, so play does not stall on it; the few residents right in front of
the player change to their `standard` body.

## Where it comes from

`tools/human/pack_human.py` builds `people.bin` from MakeHuman's CC0 data (base mesh, targets, skins, garments, hair,
eyes, teeth). It checks that every item says CC0 in its own header, drops the genital geometry, paints the base layer
into all skins, removes logos and baked light, and cuts single garments out of suits. No MakeHuman program code is
used. Sources and licences: `assets/human/LICENSES.md`.

## Tests

`cargo test --release --bin autbot charstudio` runs, among others, these checks:

- **Always clothed.** All eighteen skins have grey cloth painted over the whole trunk. People of 2, 5, 9, 13, 17, 30 and
  80, both sexes, with empty or partial clothing lists, get a top and something for the legs, and from twelve
  directions no skin of the trunk is seen past the cloth.
- **Fit.** Garments stay outside the skin and outside the layer under them.
- **Faces.** Different seeds give measurably different faces; the same seed gives the same file.
- **Expressions.** Every blend shape and viseme exists, has its aliases, and moves the face visibly and nothing far
  from it, also at crowd detail.
- **Body.** Height, weight, leg length, age and sex move the body the way they say; soles are on the ground; weights sum
  to 1 with at most four influences; the skeleton is detected as an Unreal humanoid and takes another person's walk.
- **Everything offered exists.** Every hair style, garment, pattern and facial hair makes its piece, and every picture
  named exists.
- **Budgets.** Vertex counts per detail and the size of the cached file.
- Tools: editing by name updates linked copies, skin detail is kept per copy, bad profiles give helpful errors.

## Limits

- **Eighteen skins.** Two people of the same age band, sex and ancestry share pores, moles and wrinkles; shape, tone,
  freckles, eyes, hair and beard differ.
- **Wrinkles** do not fold with expressions; they come with the skin's age.
- **Hair** is ribbons of a few dozen strands, not strands. At crowd detail single ribbons can be told apart close up.
- **Cloth and hair** are simulated on a coarse proxy (XPBD with body capsules, [CLOTH_AND_HAIR.md](CLOTH_AND_HAIR.md)).
- **Skin detail** (dirt, sweat, blood, injury) uses the skin's UVs, so marks can break at their seams.
- **Children** wear the same patterns, cut to their own bodies, and are dressed differently by default (no ties or suits).
