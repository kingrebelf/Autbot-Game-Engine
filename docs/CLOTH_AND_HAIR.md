# Cloth and hair

Characters' clothes and long hair move: a skirt swings round the legs as its wearer walks, coat tails lag behind a
turn, hems and cuffs settle, long hair hangs, sways and blows in the wind. Hair is made of **hair cards** (strips
of alpha-tested quads with generated strand textures), not shells. This works for every
[Character Studio](CHARACTER_STUDIO.md) person and for any glTF character that names its cloth parts.

![A coat and a skirt swinging mid-walk, long hair in the wind](images/cloth_walk.jpg)

## Quick start

```
create_character {profile: {sex: "female", hair: {style: "long"}, clothing: ["tshirt", "coat", "skirt", "boots"]},
                  spawn: {position: [0, 0, -4], animation: "walk"}}
cloth_state {id: 1}                      # what is simulated, how far it moved, milliseconds
set_cloth {id: 1, wind_scale: 2}         # more wind on this one
set_cloth {id: 1, garment: "coat", enabled: false}   # the coat back to plain skinning
set_settings {cloth: false}              # every character back to plain skinning
```

## Hair cards

Hair styles (`hair.style` in a profile): `bald`, `buzz`, `short`, `fade`, `bob`, `long`, `curly`, `afro`, `ponytail`,
`bun`. Bald and buzz are shells on the scalp (bald keeps a horseshoe past 40); every other style is cards over a
thin, dark scalp shell that hides the skin between them.

![Hair styles: short, fade, bob, long, curly, afro, ponytail and bun](images/hair_styles.jpg)

How a style is grown (`src/charstudio/human/hair.rs`):

- **Roots** are spread over the scalp shell by area (300 to 950 cards at standard detail, 0.4 times that at crowd
  detail, 1.6 times at hero; a bob 760). Long styles put half as many roots again over the sides and the back,
  where the hair hangs beside the face. A **fade** grows cards only on the top; its sides are a shell shaded from the hair
  colour down to the skin.
- **Guides**: one root in six grows a guide strand (one in four for long styles). It leaves the scalp at the style's `lift`, is combed away
  from the parting (picked by seed: left, middle, right or none) or towards a gather point (ponytail, bun), is
  pulled down by gravity (`droop`) and kept `volume` clear of the head by the body's distance field. Long hair is
  kept out of the face. Curly and afro strands are curled round their own axis (radius and turns per metre).
- **Clumping and frizz**: every card follows the guide nearest its root, closer towards the tip; each clump
  gathers more or less tightly, and a quarter of the cards hang loose between the clumps; noise grows towards the
  tip, and the tips end at different lengths.
- **Occlusion**: each card vertex carries how much of the light the hair around it lets in (the `_OCCLUSION`
  attribute, 0.15 to 1): its depth in the hair (its distance from the skin against the outermost card within a
  couple of centimetres) and its nearness to the root. The engine's glTF loader reads `_OCCLUSION` on any model as
  the vertices' ambient occlusion. The hair shading uses it for the sky's light and reflection, the highlights
  and half the sun, eased by the hair's brightness: light hair scatters light on into the strands beneath, dark
  hair does not, so black hair stays black and grey hair stays light.
- **Cards**: a ribbon along the strand, lying flat to the head, both faces modelled (the renderer culls back faces),
  1.3 cm (bob) to 2.4 cm wide at the root, tapering. The texture's **v axis runs root to tip**, which is the strand
  direction the renderer's hair shading reads (Kajiya-Kay with Marschner's shifted highlights,
  [RENDERING.md](RENDERING.md#skin-hair-and-layered-materials)). The material `hair_cards` is `alphaMode: MASK`,
  which the renderer dithers round its cut-off so TAA softens it.
- **Ponytail and bun**: the scalp cards end at the tie; a tail of cards hangs from it (simulated), or arcs of cards
  wrap a ball (the bun).
- **Texture**: 256 x 512, four card variants side by side (the last one sparse, for flyaways). Each strand has its
  own width, waviness, length (tips taper and end at different places) and **melanin**: the profile's colour is
  fitted to eumelanin and pheomelanin concentrations (d'Eon et al.'s absorption coefficients), each strand varies
  them, a tint makes up what two pigments cannot reach so the strands' mean is the asked colour, tips are a little
  lighter and roots darker. **Grey strands** come in from about 38 with age, as many as keep the mean at the
  profile's colour (a naturally greying person's colour already includes them).
- **Facial hair**: beards, moustaches and goatees are short cards (`beard_cards`, their own strand texture) over a
  darker shell; they are in the face mesh and follow the jaw and the visemes through the blend shapes (each card
  follows the skin vertex under its root). **Stubble** is a layer 0.4 mm off the skin cut out by a tiling stubble
  texture (`beard_stubble`), over the darkening the skin colour already has. Brows and lashes are unchanged.

Short styles are skinned to the head. Long styles (bob, long, curly, the ponytail's tail) carry pin weights for the
simulation: 1 at the root, falling to 0 between 2.5 and 11 cm along the strand.

## Cloth simulation

`src/cloth/`: `sim.rs` is the solver, `mod.rs` the engine side.

**What is simulated.** Character Studio writes, per simulated primitive, `extras.cloth {kind, piece}` and a
`_CLOTH_PIN` vertex attribute (1 follows the skin, 0 free):

| Garment | Pinned | Free |
| --- | --- | --- |
| skirt (new), dress | the waistband and bodice; the skirt's top row | the skirt to its hem |
| coat (new) | shoulders, collar, sleeves, chest | below the chest (0.4); the tails from the hips to below the knees, open at the front |
| jacket | shoulders, collar, chest | below the chest (0.4), cuffs (0.65) |
| shirt, t-shirt | above the waist | the hem (0.55), the cuffs (0.7); not simulated under a jacket or coat |
| trousers, jeans, shorts | waist and seat | the legs loosen towards the hems (0.55) |
| hair | roots | long hair, bob, curly, the ponytail's tail |

Shoes, boots and hats follow the skin.

**The proxy.** Each part's render vertices are clustered on a grid (5 cm for cloth, 3.2 cm for hair): one particle
per occupied cell at the members' mean, with their mean pin (a cell holding a fully pinned vertex is pinned) and the
skin influences of the member nearest the mean. Render triangles give the stretch edges and the proxy triangles;
the three straightest pairs of neighbours through each particle give bending constraints, which works for sheets and
for the chains that hair cards make alike. Constraints between two pinned particles are dropped.

**The solver** is XPBD with small steps: 4 substeps of one pass each at full detail, 2 at reduced detail. Each
substep: gravity, air drag towards the wind (along the sheet's normal for cloth, all round for hair) and damping;
stretch (nearly inextensible, softened by `stiffness`) and bending constraints; a soft attachment of each partly
pinned particle to its skinned target (stiffer as the pin rises), a tether that keeps it within `0.35 m x (1 - pin)`;
then collisions. Fully pinned particles sit on their targets, which are interpolated through the substeps.

**Collisions.** Capsules fitted to the skeleton: for each bone with enough skin under it, a capsule from its head
to its farthest child (a sphere for a leaf bone such as the head), its radius a low percentile of the skin's
distance from the bone, so it lies inside the body and cloth at rest is never pushed. Particles are kept 6 mm
outside. A broad phase once a frame picks the capsules within reach of each particle. Also the floor, and when the
character sits (`interact`'s sit layer) a seat under the thighs, so a skirt or coat lies on the chair.

**Into the render mesh.** Every simulated render vertex takes the offset (simulated minus target) of the three
nearest particles among its own cluster's and its neighbours', weighted by inverse squared distance (8-bit weights);
normals likewise. The GPU skinning shader adds these after the bones (`shaders/skin.wgsl`, the `cloth` buffer), so
cloth goes through the same path as everything skinned: entity vertex buffer, shadows, culling, and the ray-traced
BLAS rebuild of moving meshes. With `gpu_skinning` off the CPU adds them.

**Motion of the entity.** The simulation is in model space. When the entity moves or turns, 75 % of each
particle's place in the world is kept (inertia, less from 5 m/s and none from 12 m/s, so riding in a car does not
blow a skirt away). A move of more than 2.5 m in a frame, a turn of more than 75 degrees or a new scale is a
**teleport**: every particle goes back on the body. Rag dolls and seats need nothing special: the targets follow the
pose, and the tethers and capsules keep the cloth with the body.

**Wind** is the gust field the trees sway in (`wind` setting, the same travelling gust fronts as
`shaders/veg.wgsl`), about 3.5 m/s times `wind` in a gust.

**Level of detail.** Within `cloth_distance` (15 m) of the camera: full detail within 60 % of it, reduced beyond;
over the next quarter the offsets fade to nothing (no pop), and beyond that the character is plain skinned. The
nearest characters are simulated first within `cloth_budget` free particles (40,000). Distances come from what the
last rendered frame saw (the animation level of detail's), so population residents in crowd detail are only
simulated when they are near.

## glTF characters

Any skinned glTF model can name what to simulate in the entity's `data.cloth`:

```
spawn_entity {mesh: "models/hero.glb", animation: "walk",
              data: {cloth: {materials: ["Skirt", "Coat"], pin: "bone_distance",
                             pin_bones: ["spine_01", "spine_02", "clavicle_l", "clavicle_r"], pin_radius: 0.2}}}
```

| Field | Meaning |
| --- | --- |
| `materials` / `meshes` / `primitives` | Which primitives: by material name, mesh name, or index in load order. |
| `kind` | `cloth` (default) or `hair` (drag all round, stiffer bending). |
| `pin` | `"vertex_color"`: the red channel of `COLOR_0` (white pinned, black free); `"bone_distance"`: pinned within 30 % of `pin_radius` of the `pin_bones` segments, free beyond `pin_radius`; a number for all; left out, the file's `_CLOTH_PIN` attribute if it has one, else 0.5. |

A file can also carry `extras.cloth {kind, piece}` and `_CLOTH_PIN` on its primitives as Character Studio writes
them. Capsules are fitted to the primitives whose material is named `skin`, or to everything not simulated.

## Tools and settings

| Tool | What it does |
| --- | --- |
| `cloth_state {id?}` | One character: simulated, level of detail, distance, fade, particles, capsules, each part (kind, particles, pinned, how far it moved), resets, ms. Without id: totals and every model's proxy. |
| `set_cloth {id, garment?, enabled?, stiffness?, damping?, wind_scale?, reset?}` | Tune one character; with `garment` (a kind such as skirt or coat, hair, or a part name) only that part is switched. |

| Setting | Default | Meaning |
| --- | --- | --- |
| `cloth` | true | Simulate cloth and hair at all. |
| `cloth_budget` | 40,000 | Free particles simulated per frame, nearest characters first. |
| `cloth_distance` | 15 m | Range of the simulation (fade over the next quarter). |

## Numbers

Measured headless on lavapipe (software Vulkan) on a 4-core cloud machine, so the rendering shares the CPU with
the simulation; `cloth_state {}` gives `ms`, the whole cloth step of a frame (all characters, on the frame pool).

| Characters | Model | Particles (free) each | Cloth ms a frame |
| --- | --- | --- | --- |
| 1 | standard, long hair, coat over a skirt (109k vertices) | 1,912 (1,267) | about 1.0 |
| 10 | the same | 1,912 (1,267) | about 3.2 |
| 50 | crowd detail, the same clothes (38k vertices) | 1,686 (1,096) | 7.5 for the nearest 36 within the default budget (the other 14 plainly skinned); 9.5 for all 50 with `cloth_budget: 60000` |

One character's own step is 0.4 to 0.8 ms on one core (4 substeps). Building the proxy of a model takes 15 to 45 ms
once, when it first appears. The GPU cost is the three extra reads per simulated vertex in the skinning pass.
Proxies: hair 600 to 800 particles for long hair, a coat about 800, a skirt about 340, trousers about 470.

## Tests

`cargo test --release --bin autbot cloth` (11 tests, about 2 s):

- A hanging sheet in a gust: no edge stretched more than 3 %, the energy damped away, nothing explodes over 900 steps.
- Pinned particles follow a moving, turning skin exactly.
- Cloth dropped over a capsule never ends up inside it.
- Switching to fewer substeps moves no particle more than 1 cm in a frame; the fade scales the offsets.
- Teleports reset (every particle on its target, at rest); walking does not.
- Hair cards are identical for a seed and differ for another; the texture is cut out (clear and solid texels), uvs run
  root (pinned) to tip (free), cards have both faces, the scalp shell stays; an old person's texture has grey strands.
- The strands' mean colour is the asked colour; darker hair holds more eumelanin.
- Long hair and a skirt on a generated person in a strong wind while it turns: finite, moving, and no free particle
  inside a capsule.
- The .glb carries the pins: the engine reads the hair and skirt parts and their pins from the file, and a part named
  by material with pins by bone distance.

## Limits

- **Ray-traced and raster shadows treat cards as solid**: the entity shadow pass and the ray-traced BLAS take whole
  triangles (as for other entity meshes), so hair casts the shadow of its volume, not of its strands. A non-opaque
  any-hit path for entity cards (like the plants' leaf cards) is not done.
- No self-collision and no collision between layers (a coat over a skirt is kept apart only by both staying near
  the body). Cloth does not collide with the world (walls, other characters) apart from the floor and a seat.
- The proxy is coarse (5 cm): folds smaller than that come only from the skinned shell.
- Hair under a hat stays a shell. Brows and lashes are not cards.
- Cards are drawn opaque with a dithered cut-out; without TAA they look grainy.
- Dark hair keeps its colour in daylight now (occlusion per card vertex), but the occlusion is a per-vertex estimate,
  not traced: hair under a hat brim or against a collar is not darkened by them. Short spiky styles (afro, fade's top) look
  like spikes more than like coils.
- A coat over a skirt: both are simulated but not against each other, so the skirt can show through the coat's
  open front and seams when they swing.
