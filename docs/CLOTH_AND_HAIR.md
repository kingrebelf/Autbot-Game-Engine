# Cloth and hair

Characters' clothes and long hair move: a skirt swings round the legs as its wearer walks, coat tails lag behind a
turn, hems and cuffs settle, long hair hangs, sways and blows in the wind. Hair is made of thousands
of narrow **ribbons of strands**, grown in code. This works for every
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

## Hair

Hair styles (`hair.style` in a profile): `bald`, `buzz`, `short`, `fade`, `bob`, `long`, `curly`, `afro`, `ponytail`,
`bun`. Nothing of it is a modelled sheet: every head of hair is grown for its person (`src/charstudio/human/groom.rs`),
beards, brows and lashes too (`bristles.rs`).

![Hair styles: short, fade, bob, long, curly, afro, ponytail and bun](images/hair_styles.jpg)

- **Growing.** Roots are spread evenly over the scalp inside a hairline that knows temples, nape and ears. Each ribbon
  (6 to 14 mm wide, 3 to 18 rows of vertices) is combed step by step along the style's flow: from a parting, round the
  crown's whorl, back to a tie. Then its weight takes over. It stays outside the skull, the ears, the neck, a collar, and
  inside a hat. Ribbons of one lock draw together towards their tips and wave or curl together.
- **Layers.** A thin cap over the scalp, so that no skin shines through; full locks; thinner ones; a few stray hairs.
- **One's own.** The seed sets the length, the side of the parting, how wavy the hair is, how full, the way a short cut
  is combed, a fringe. With age men's hairlines recede at the temples and thin on the crown. The styles `short`,
  `curly` and `fade` on tightly coiled hair are short coils.
- **The picture** (`strands.rs`) is one atlas of 2048 x 1024 texels, drawn in code and shared by everybody. It holds no
  colour: how light each strand is, a number of its own, and the cut-out. Whole numbers added to a ribbon's uv say how
  light the ribbon is and how much of it is grey, and `strand_colour` in `pbr.wgsl` makes the colour: a lighter strand
  has less pigment (brighter and less red), roots are darker, and grey hair is dark hair with white strands among it.
- **Occlusion.** Each vertex carries how much light the hair around it lets in (the `_OCCLUSION` attribute): less near
  the skull. The engine's glTF loader reads `_OCCLUSION` on any model as the vertices' ambient occlusion. The hair
  shading eases it by the hair's brightness: light hair scatters light into the strands beneath, dark hair does not, so
  black hair stays black.
- **Shading.** The materials (`hair_strands`, `beard`, `eyebrow`, `eyelash`) are `alphaMode: BLEND` with
  `extras.strands`: cut out by a dither of their alpha, which TAA averages into soft strands, and lit as hair (Kajiya-Kay
  with Marschner's shifted highlights, each strand's a little off its neighbour's,
  [RENDERING.md](RENDERING.md#skin-hair-and-layered-materials)). Ribbons are lit by the outline of the whole head of
  hair more than by their own faces.
- **Beards** follow the way hair grows on a face, short on the cheeks and long at the chin. Stubble is single hairs.
  Brows are a hundred ribbons of a few hairs, upright by the nose and lying along the tail. All of these are in the
  face mesh and follow the jaw, the lids and the visemes.
- **Detail.** `crowd` people have a fifth of the ribbons, twice as wide; `hero` people twice as many, narrower.

`tools/hair_lab` builds the generator on its own with a small software renderer, to see a change of a style in seconds
instead of after an engine build.

Short styles are skinned to the head. Long hair and the bob carry pin weights for the simulation: 1 above the chin,
falling to 0 over 16 cm; a ponytail is free below its tie.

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

**In a crowd** not everyone is stepped in every frame: past half of `cloth_distance` it is every 2nd frame (but every one for somebody walking in cloth down to the shoes), out of view
every 4th, with the time in between made up (`held` in `cloth_state` counts those who waited). The offsets are relative
to the moving body, so clothes follow it in every frame all the same.

**Collisions.** Capsules fitted to the skeleton: for each bone with enough skin under it, a capsule from its head
to its farthest child (a sphere for a leaf bone such as the head), its radius a low percentile of the skin's
distance from the bone, so it lies inside the body and cloth at rest is never pushed. Particles are kept 6 mm
outside. A broad phase once a frame picks the capsules within reach of each particle. Also the floor, and when the
character sits (`interact`'s sit layer) a seat under the thighs, so a skirt or coat lies on the chair.

**Into the render mesh.** Every simulated vertex of cloth takes the offsets (simulated minus target) of the corners of
the proxy triangle it lies on, by its place there, so that an outline stays smooth between particles. An apron
(`cloth:apron`) lies on its skirt's triangles and goes with it. Hair takes the offsets of the three nearest particles
among its own cluster's and its neighbours', weighted by inverse squared distance (8-bit weights); normals likewise. The GPU skinning shader adds these after the bones (`shaders/skin.wgsl`, the `cloth` buffer), so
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

`cargo test --release --bin autbot cloth` (12 tests, about 2 s):

- A hanging sheet in a gust: no edge stretched more than 3 %, the energy damped away, nothing explodes over 900 steps.
- Pinned particles follow a moving, turning skin exactly.
- Cloth dropped over a capsule never ends up inside it.
- Switching to fewer substeps moves no particle more than 1 cm in a frame; the fade scales the offsets.
- Teleports reset (every particle on its target, at rest); walking does not.
- Long hair is pinned at the scalp and free at the tips.
- Hair pictures are cut out (clear and solid texels) and take the asked colour.
- Hair grows on the scalp only, lies outside the head and off the eyes, keeps to a budget at each detail, and the same
  seed gives the same hair.
- Long hair and a skirt on a generated person in a strong wind while it turns: finite, moving, and no free particle
  inside a capsule.
- The .glb carries the pins: the engine reads the hair and skirt parts and their pins from the file, and a part named
  by material with pins by bone distance.

## Limits

- **Ray-traced and raster shadows treat ribbons as solid**: the entity shadow pass and the ray-traced BLAS take whole
  triangles (as for other entity meshes), so hair casts the shadow of its volume, not of its strands. A non-opaque
  any-hit path for entity cards (like the plants' leaf cards) is not done.
- No self-collision and no collision between layers (a coat over a skirt is kept apart only by both staying near
  the body). Cloth does not collide with the world (walls, other characters) apart from the floor and a seat.
- The proxy is coarse (5 cm): folds smaller than that come only from the skinned shell.
- Ribbons are drawn opaque with a dithered cut-out; without TAA they look grainy.
- Dark hair keeps its colour in daylight now (occlusion per card vertex), but the occlusion is a per-vertex estimate,
  not traced: hair under a hat brim or against a collar is not darkened by them.
- A coat over a skirt: both are simulated but not against each other, so the skirt can show through the coat's
  open front and seams when they swing.
