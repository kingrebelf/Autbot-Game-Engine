# Rendering

What the renderer draws each frame, how it is lit, and which settings control each part. Read
[ARCHITECTURE.md](ARCHITECTURE.md) first for the overall structure. Source: `src/renderer.rs`, `src/postfx.rs`,
`src/shadows.rs`, `src/hiz.rs` and `shaders/*.wgsl`.

![Late afternoon light through the forest](images/golden_hour.jpg)

## Contents

- [Platform](#platform)
- [The frame](#the-frame)
- [One lighting model](#one-lighting-model)
- [Shadows](#shadows)
- [Ray-traced shadows](#ray-traced-shadows)
- [Global illumination](#global-illumination)
- [Textured materials (PBR, up to 8K)](#textured-materials-pbr-up-to-8k)
- [Wet weather and puddles](#wet-weather-and-puddles)
- [Glass and refraction](#glass-and-refraction)
- [Sky occlusion map](#sky-occlusion-map)
- [Ambient occlusion and bounce light](#ambient-occlusion-and-bounce-light)
- [Sky, sun, stars and clouds](#sky-sun-stars-and-clouds)
- [Volumetric mist and fog](#volumetric-mist-and-fog)
- [Temporal anti-aliasing](#temporal-anti-aliasing)
- [Bloom, exposure and tone mapping](#bloom-exposure-and-tone-mapping)
- [Terrain, water, vegetation, grass, entities](#terrain-water-vegetation-grass-entities)
- [Screenshots](#screenshots)
- [Settings at a glance](#settings-at-a-glance)
- [Limits](#limits)

## Platform

- **API:** [wgpu](https://wgpu.rs). On Windows it runs on Vulkan or DirectX 12 and chooses one itself. Set the
  environment variable `WGPU_BACKEND` to `dx12` or `vulkan` to force one.
- **Adapter:** the high-performance GPU is requested (the dedicated card on a laptop).
- **Shaders:** WGSL, embedded in the executable at build time. `shaders/common.wgsl` and
  `shaders/lighting.wgsl` are shared by every scene shader; `shaders/planet.wgsl` is the terrain generator.
- **Colour:** the scene is rendered in HDR (16-bit float) and converted for the display in the last pass.
- **Depth:** reverse-Z with an infinite far plane, which is what lets one depth buffer cover a leaf in front of
  the camera and a moon thousands of kilometres away.
- **Coordinates:** everything on the GPU is relative to the camera ([UNIVERSE.md](UNIVERSE.md#why-f64-and-the-floating-origin)).

## The frame

All passes are recorded into one command buffer per frame (`Renderer::render`).

| # | Pass | What it does |
| --- | --- | --- |
| 1 | Compute | Bakes the sky lookup texture. Culls vegetation tiles, then instances, and chooses levels of detail ([VEGETATION.md](VEGETATION.md#culling)). Prepares the grass grid. |
| 2 | Shadow cascades | Depth of terrain, vegetation and entities as seen from the sun, in up to four cascades. Far cascades are not redrawn every frame. |
| 3 | Sky occlusion map | Depth of the vegetation around the camera, seen from straight above. |
| 4 | Main | Depth pre-pass for near vegetation, then near vegetation, far vegetation (impostors), entities, terrain, grass, sky, water. |
| 4b | Glass | Only when see-through glass is in view (`glass_refraction`): the opaque picture is copied, then car glass, the kit's clear glass and glTF `BLEND` materials are drawn over it, then the particles ([Glass and refraction](#glass-and-refraction)). |
| 5 | Hi-Z | Builds a depth pyramid from the finished depth buffer. Next frame's culling uses it to skip hidden vegetation. |
| 6 | Post-processing | Volumetric mist (half resolution) and its composite, TAA, screen-space AO and bounce light (used by the next frame), bloom, automatic exposure, tone mapping, grading and sharpening. HUD and console text last. |

Vegetation is drawn before terrain in the main pass because trunks and crowns near the camera hide much of the
ground, which saves work in the terrain shader. The sky only fills pixels nothing else covered. Water is last
because it is blended.

## One lighting model

Every material (terrain, bark, leaves, grass, entities) fills in a small `Surface` description (albedo, normal,
roughness, how much light passes through, its own occlusion) and calls one function, `lit()` in
`shaders/lighting.wgsl`. Nothing else contains lighting equations, so all surfaces react to the sun, the sky
and shadows in the same way.

`lit()` combines:

- direct sun light with a physically based specular term (GGX) and soft shadows
- light passing through thin surfaces, which makes leaves glow when the sun is behind them
- sky light from the sky lookup texture, reduced by how much of the sky the point can see
- ambient occlusion and one bounce of indirect light from the previous frame
- a canopy term for light that reaches the forest floor after passing through and bouncing between leaves

## Shadows

Four cascades. Each is a sphere centred on the camera, so its coverage does not change when the camera turns;
that gives more shadow texels per metre than fitting cascades to the view, and makes a rendered cascade reusable
for several frames.

- The nearest cascade is rendered every frame. The second, third and fourth are re-rendered every
  `shadow_update_near`, `shadow_update_mid` and `shadow_update_far` frames (2, 2 and 4 by default) and
  re-positioned relative to the moving camera in between.
- Sampling is contact-hardening (PCSS): 8 rotated taps find how far above the point the caster is, and 8 more
  blur over the penumbra the sun's disc (`sun_angle`) gives at that distance: sharp where a trunk meets the
  ground, wide under a high crown. The rotation changes per frame and TAA averages it.
- Shadow casters use lower levels of detail than the visible trees (`shadow_lod_bias`,
  `shadow_far_lod_bias`), and casters smaller than `shadow_min_texels` in the shadow map are skipped.
- `shadow_resolution` is the size of each cascade, `shadow_distance` how far shadows reach, `shadow_strength`
  fades them out.

## Ray-traced shadows

On a GPU that can ray trace (wgpu ray queries on Vulkan or DirectX 12: NVIDIA RTX, AMD Radeon RX 6000 and newer,
Intel Arc, and Mesa's lavapipe), sun shadows are traced instead (`src/raytrace.rs`, `shaders/rt.wgsl`). The log
says `ray tracing: available` at start-up and `get_state` has `render.rt_available` and what the structure holds
(`render.rt`).

- **What is in it.** One top-level acceleration structure is rebuilt every frame from:
  - the **terrain**: one bottom-level structure per patch of the ground cache, built from the very vertices that
    are drawn, rebuilt when a patch is worked out again. Every patch the camera or the cascades use is in it, up
    to 40 km away;
  - the **plants** of the tiles within `rt_distance`: one structure per species and size class from its finest
    mesh. Bark, stones and caps are opaque; leaf cards are cut out by the leaf texture as the rays pass through
    them, so the flecks of sun under a tree have the shape of its leaves. Their cut-outs are slid about a little
    with the wind, so the flecks flicker as the crown moves;
  - the **entities**: one structure per mesh, rebuilt whenever an animated model or a soft-body car writes new
    vertices.
- **The ray.** Each pixel sends one ray towards a random point of the sun's disc (`sun_angle`, 0.53° like the
  real Sun). Penumbrae come out as wide as they really are, sharp at contact and wider with distance; TAA averages
  the rays over frames.
- **Distance.** Within `rt_distance` everything casts traced shadows. Beyond, the plants' shadows come from the
  cascades and the terrain's still from rays, so mountains shade valleys at any distance, not only within
  `shadow_distance`. The hand-over is dithered.
- **Left out.** Grass, animals and particles are not in the structure (grass and animals did not cast shadows
  before either). Plants are placed as the vertex shader places them, without wind; the per-stone shapes of loose
  boulders are approximated by their archetype's mesh.
- **Off.** `raytracing: false` uses the cascades with the same contact-hardening blur. `AUTBOT_RAYTRACING=0` at
  start-up keeps ray queries off the GPU entirely (for a driver that misbehaves). The cascades are still drawn
  with ray tracing on: the volumetric mist reads them for its sun shafts.

## Global illumination

With ray tracing available and `gi` on (the default), the diffuse light that does not come straight from the sun
is traced too (`shaders/gi_update.wgsl`, the end of `shaders/rt.wgsl`): sky light, the shade under trees, light
bounced off sunlit ground, leaves, trunks, rocks and entities, and the dark under overhangs.

- **Light probes.** Three nested grids of 32 x 16 x 32 probes follow the camera, 2.5 m, 10 m and 40 m apart
  (80 m, 320 m and 1.3 km across; the floor of each grid sits a little under the ground below the camera). A
  probe holds the light arriving from every direction as a linear spherical harmonic per colour. The grids scroll
  with the camera and every lattice point keeps its slot, so moving only fills in the probes that came into view.
- **Refreshing.** Each frame `gi_probes` probes (2048 on `high`, every probe every 24 frames) cast 64 rays each.
  A ray that escapes brings back the sky; one that hits finds the colour of what it hit (the ground's own recipe
  from the ground cache, the leaf texture, bark, entities), lights it with the sun through a shadow ray and with
  the probes' own light there, so the light bounces again every refresh. Leaves are lit from both sides: light
  falling on a crown diffuses down through it. New samples are blended into the old (85 %), so the light settles
  over a few refreshes. A probe that sees the underside of the ground on many rays is buried and gives no light.
- **Shading.** `lit()` takes the probe light at every pixel from the finest grid that covers it (trilinear, with
  probes behind the surface weighted down), in place of the estimated sky, canopy and ground light and of the
  screen-space bounce. Beyond the grids, the estimate stays. SSAO still darkens small creases.
- **Settings.** `gi` switches it, `gi_probes` sets the refresh rate, `gi_bounce` (2) scales the bounced light: at
  1 the shade of dense woods is very dark, as only part of the light that scatters about inside the crowns is
  traced. `AUTBOT_GI_DEBUG=1` shows the probe light alone (red where none reaches), `=2` the estimate it replaces.

## Textured materials (PBR, up to 8K)

glTF models (static and animated) and BeamNG vehicles are drawn with their full material textures, per pixel
with mip maps and 16x anisotropic filtering (`src/pbr.rs`, `shaders/pbr.wgsl`), on GPUs with texture binding
arrays (desktop Vulkan and DirectX 12, Metal on Apple silicon). The log says `textured materials: available`;
`get_state` has `render.textures_available` and `render.textures` (registered, on the GPU, MB, largest side).

- **Maps.** glTF: base colour, normal (scale), metallic-roughness, occlusion (strength), emissive, alpha cut-out
  (`alphaMode: MASK`), all on the first uv set. BeamNG (first stage of a material): `normalMap` (DirectX
  convention), `roughnessMap`, `metallicMap` and, where no paint layer covers the material, the colour map; painted
  panels keep the paint worked out from the palette, mask and configuration, now with the panel's normal map.
  Normal maps need no stored tangents: the tangent frame comes from screen derivatives of position and uv.
- **Size and budget.** Textures load at their own size up to `texture_size` (256 to 8192, so 8K where the source
  is 8K), within `texture_budget` MB of GPU memory: one that would not fit loads at half the size, and again,
  until it does. DDS files load from their own mip level of the right size. The presets set both (high 4K and
  2 GB, ultra 8K and 4 GB). Changing `texture_size` reloads every texture.
- **Streaming.** Decoding and mip generation run on a background thread; finished textures go up to the GPU at
  most 96 MB a frame. Until a texture is there, the model is drawn with the colours baked into its vertices (as
  every model was before), so nothing is ever blank: it sharpens as its textures arrive.
- **Limits.** 1024 textures and 4096 materials in all. Metals keep the engine's grey reflection (their colour
  goes into the diffuse). Textures on a second uv set and texture transforms are left out. Materials with
  `alphaMode: BLEND` are see-through, drawn in the glass pass ([Glass and refraction](#glass-and-refraction)).
  The ground and the plants keep their procedural textures. `AUTBOT_PBR=0` turns the feature off.

## Wet weather and puddles

Rain wets the world and it dries again afterwards (`src/weather.rs` `Wetness`, `lit()` in `shaders/lighting.wgsl`).

![A town street in a downpour, before (left) and with wetness and puddles (right)](images/wet_street_puddles.jpg)

- **Wetness over time.** The engine keeps two numbers that follow the rain in real seconds: how wet open surfaces
  are and how full the puddles are. Surfaces soak within a minute or two of rain (a downpour in about a minute, a
  drizzle in a few); puddles fill more slowly, to a level set by how hard it rains. When the rain stops the film
  of water evaporates at a steady rate, a soaked surface drying in about a quarter of an hour under a grey sky
  (20 minutes in still air) and much faster in sun and wind; puddles last about three times as long as the film. A scene or screenshot that starts in
  rain starts soaked. `get_sky` shows both under `weather` (`wetness`, `puddles`). `wetness` 0..1 holds a value
  whatever the weather (-1, the default, follows the rain).
- **Porous and smooth surfaces.** What is open to the sky (the sky visibility of the surface, so not under trees)
  and faces up gets wet; steep faces carry less. Porous materials (rough: stone, brick, concrete, soil, bark,
  thatch) darken most, to about half their brightness, as water fills their pores; smooth ones (glass, metal,
  gloss paint) hardly darken. Once the pores are full a film of water lies on top and lowers the roughness
  (to about 0.07 on smooth surfaces, 0.3 on porous ones), so highlights tighten and the sky shows in them. The
  film's smoothing fades from 80 m to 600 m away, where a pixel covers bumps the normal does not have (else
  distant wet slopes glint white like snow).
- **Puddles.** Water collects in the low spots of level ground: on the terrain (open soil and worn ground, not on
  slopes, sand, rock, the shore or much under trees) and on the building kit's roads, cobbles, paving, dirt tracks
  and kerbs (materials 43 to 46 and 55; more than about 2 degrees of slope and none lies). Each material has a
  lowness: broad dips a few metres across from noise, plus its own hollows, the gutters along a road's edges and
  its wheel ruts, the joints between setts and slabs, the ruts of a dirt track. The water rises through these in
  order as the puddles fill, so in a drizzle the joints and gutters fill first and in a downpour the dips join up
  into sheets. A puddle is level (the material's bump is gone), smooth (roughness 0.02), reflects like water
  (f0 0.02), shows the bed darker through it, and while it rains carries rings from the drops (`rain_rings_fine`).
  `puddles false` turns them off.
- **What a puddle reflects.** The sky, from the sky model, everywhere. Within about 80 m of the camera also the
  scene: last frame's picture, marched along the reflected ray as the water does (`reflect_scene`), and where that
  cannot tell (the reflected thing is off screen or hidden), on GPUs that ray trace, one ray against the
  acceleration structure (`rt_reflect` in `shaders/rt.wgsl`) against the ground and the entities (plants are left
  out: a closest-hit query that tests leaf cards crashed the software Vulkan driver in a fragment shader, and the
  screen already shows most trees): what it meets is shaded roughly (a plain surface of the kind hit in the light
  probes' light, and the sun unless a second ray finds it shaded), so buildings and cars darken the sky in the
  puddle where they stand. Without ray tracing the sky shows there instead.

## Glass and refraction

![A car's side windows with glass_refraction off (left) and on (right): the seats and the street beyond show](images/car_glass_refraction.jpg)

Glass that has something real behind it is see-through (`glass_refraction`, on): car windows (BeamNG material
`M_VEH_GLASS`, 60), the building kit's glass with no room behind it (bus shelters, lantern glass, the north lights
of sawtooth roofs, a fountain's water) and glTF materials with `alphaMode: BLEND`. Building windows keep their
interior-mapped rooms and are not affected.

- **Pass.** After the opaque scene (and the water) the HDR target is copied, and a glass pass draws only those
  triangles over it (`fs_glass` in `shaders/entity.wgsl`), both faces, writing depth so the nearest pane wins;
  the particles follow in the same pass so smoke in front of a window stays in front. The opaque pass skips these
  triangles. No glass in view: no copy and no pass. TAA, bloom and the rest run on the result as usual (the
  renderer is single-sample, so there is no MSAA resolve to worry about).
- **Refraction.** The view ray is bent by Snell's law at the glass (n = 1.5); the scene copy is read where the
  bent ray lands a short way behind the pane (4 cm for panes, whose two faces undo each other's bending, so only
  curved and wavy glass shifts what is behind it; 25 cm for glTF objects). A lookup that would leave the screen
  reads straight behind instead.
- **Absorption.** The light that gets through is tinted by Beer-Lambert over the path through the glass, which
  grows at a slant: car glass 4.5 mm with a faint green, the kit's glass 8 mm tinted by its colour (the
  fountain's water a deeper green). Fresnel (Schlick, f0 0.04) takes the reflected share at both faces.
- **Reflection.** `lit()` with a black, smooth (roughness 0.02) surface gives the sky's reflection, the sun's
  glint and the lamps' highlights. A glTF `BLEND` material is its own lit colour by its alpha over the refracted
  scene, plus the reflection.
- **Shadows.** Clear glass casts no shadow in the cascades and is left out of the ray-tracing acceleration
  structure, so sunlight reaches a car's seats and a bus shelter's bench. glTF `BLEND` materials still cast
  cascade shadows.
- **Limits.** One layer: glass seen through other glass shows the first pane only (both are drawn; the nearer
  wins). What lies behind is read from the screen, so things off screen are not refracted in. Car glass has one
  tint for every mod (BeamNG's glass textures say little about it). glTF `BLEND` is see-through only on GPUs with
  texture arrays (elsewhere it stays opaque, as before), and `KHR_materials_transmission` and `volume` are not
  read. With `glass_refraction` off this glass is drawn as before, as a dark mirror.

## Sky occlusion map

Under trees, most of the sky is hidden, so the forest floor should be darker than a clearing even where no
direct shadow falls. The engine renders the vegetation within 160 m of the camera from straight above into a
1024 x 1024 depth map every frame. `lit()` compares each shaded point with that map over a wide, soft area and
gets the fraction of sky it can see. The result is broad ambient shade under every tree and brighter glades.
Outside the map each material falls back to its own estimate from forest density.

Setting: `sky_occlusion` (0 turns the map off).

## Ambient occlusion and bounce light

After TAA, a screen-space pass looks at the depth buffer around each pixel and computes:

- **ambient occlusion:** how enclosed the point is by nearby geometry (creases between roots, the base of a
  trunk, the inside of a bush)
- **bounce light:** light reflected from nearby lit surfaces, so a sunlit trunk tints the ground beside it

The result is stored and used by the *next* frame's shading, reprojected to where each surface has moved. This
feedback loop costs one pass and gives every material indirect light.

Settings: `ao` (0 to 2), `bounce` (0 to 4).

## Sky, sun, stars and clouds

`shaders/sky.wgsl`

- **Sky lookup:** single scattering in the atmosphere (Rayleigh and Mie) is integrated every frame into a small
  256 x 128 texture. The sky dome, the fog colour and the ambient light all read from it, so they always agree
  with the time of day.
- **Sun:** its direction comes from the positions and rotations of the bodies, so day and night depend on where
  you are on which planet. Its colour reddens near the horizon.
- **Atmosphere strength** is a property of each body (`atmosphere`, 0 to 1): Selene has none and a black sky.
- **Stars** are fixed to the star system and appear when the sky is dark.
- **Other bodies** (the moon, the other planet, the star) are drawn as lit spheres at their real positions.
- **Clouds:** one cumulus layer, lit by a short march towards the sun. They are part of the sky: they cast no
  shadows on the ground and you cannot fly through them.

From orbit the same shaders draw the atmosphere as a thin shell around the planet.

## Volumetric mist and fog

- **Mist** (`mist`): at half resolution, the engine marches along each view ray through a layer of mist near the
  ground and tests the shadow map at every step. Lit parts of the mist scatter sun light towards the camera, so
  sun shafts appear between trees and under the canopy edge. 0 turns the pass off.
- **Height fog** (`fog_density`, `fog_falloff`): an analytic exponential fog applied in the scene shaders, tinted
  by the sky lookup. It gives distant ridges their separation.

## Temporal anti-aliasing

`taa` (on by default). The camera is shifted by less than a pixel in a different direction each frame and the
frames are blended with a reprojected history, clamped to the colours of the current neighbourhood to avoid
ghosting. Besides smoothing edges, TAA is what integrates the dithered effects into clean results: soft shadow
taps, the cross-fade between tree levels of detail and the leaf alpha edges.

`msaa` (1 or 4 samples, restart needed) is available in addition. `sharpen` restores the crispness TAA takes away.
`render_scale` renders the scene at a fraction (or multiple) of the window's resolution.

## Bloom, exposure and tone mapping

1. **Bloom** (`bloom`): the image is downsampled through 6 levels and added back, giving a soft glow around very
   bright areas (the sun through leaves, emissive entities).
2. **Automatic exposure** (`exposure_speed`, `exposure`): the average brightness of the image is measured and the
   exposure adapts over time, like an eye or a camera: walking from a meadow into dense forest brightens the
   image after a moment. `exposure` multiplies the result.
3. **Tone mapping** (`tonemap`): `agx` (default) is a filmic curve that keeps colours from clipping to pure
   white or over-saturating in bright light; `aces` has more contrast.
4. **Grading:** `contrast` (above 1 it is a smooth S-curve, so shadows deepen and highlights roll off without clipping), `saturation`, `white_balance`, `vignette`, then `sharpen` and a dither against banding. In the photoreal style muted colours gain a little more than vivid ones and shadows lean cool while highlights lean warm.
5. HUD, menu and console text.

## Terrain, water, vegetation, grass, entities

- **Terrain** (`shaders/terrain.wgsl`): cube-sphere quadtree patches, displaced by the body's terrain recipe in
  the vertex shader. The fragment shader chooses ground materials from height, slope, forest density and
  moisture and blends 8 generated ground textures. Beyond `tree_distance` it paints the forest canopy, so the
  planet looks forested from any distance.
  **Relief.** Up close the ground has real depth, by the same rule as bark: each ground layer has a height map
  (the alpha of its first texture), a normal map made from it, and a depth in metres (`GROUND_RELIEF` in
  `src/groundtex.rs`, the same table in the shader): bedrock joints 5 cm, scree 3.5 cm, moss 2 cm, soil 1.5 cm,
  leaf litter 1.2 cm, needles 0.8 cm, sand 0.6 cm, turf 0.4 cm. Within about 8 m the view ray is traced into the
  layer that covers the spot (on rock once for each projection it is laid from), a short second trace towards
  the sun gives the layer's own shadow (`Surface.sun_occ`), and cavities are darkened by their depth; it fades
  out by 15 m. Sun cracks in dry mud are a formula, not a texture, and get their 1.5 cm the same way. The top of
  the relief is the mesh surface, so plants, stones and litter still stand on the ground. Boulders and outcrop
  blocks are vegetation meshes (`shaders/veg.wgsl`) and are not covered by this.
  A height map can only hold what its texels resolve, and the far rock tile has 15 mm texels: a groove
  narrower than about five of them, or a step inside one, comes back from the bilinear filter as a row of pits
  one texel apart wherever it runs at an angle to the grid, and the trace shows every one. The bedding seams of
  the rock layer are therefore five texels wide in the height (the dark line in the colour stays narrow), beds
  reach their level over five texels, and a healed bedding plane has no seam from either side (`rock()` in
  `src/groundtex.rs`). `AUTBOT_DUMP_GROUND=<dir> cargo test --release dump_ground -- --ignored` writes each
  layer's height map for a look without a GPU.
- **Water** (`shaders/water.wgsl`): the sea-level sphere, drawn with the terrain's patches wherever the ground
  dips below it. Depth sets colour and opacity; the surface reflects the sky lookup and the sun. It does not
  reflect terrain or trees and does not flow.
- **Vegetation** (`shaders/veg.wgsl`): see [VEGETATION.md](VEGETATION.md).
- **Grass** (`shaders/grass.wgsl`): no stored data; blades are generated around the camera each frame.
- **Entities** (`shaders/entity.wgsl`): primitives, `tree:` meshes and glTF models with a colour and an emissive
  strength, lit by the same `lit()`. One draw call each, at most 4,096 drawn.

## Screenshots

`screenshot`, `multi_view`, `camera_path`, the `shot` command and `F2` render the frame into an off-screen
texture of the requested size, so pictures do not depend on the window: any size up to 7680 x 4320 can be
captured from a small window or from headless mode. Several frames are rendered first so that TAA, exposure
and the feedback effects have settled.

## Settings at a glance

| Feature | Settings |
| --- | --- |
| Shadows | `shadow_resolution`, `shadow_distance`, `shadow_strength`, `shadow_update_near/mid/far`, `shadow_lod_bias`, `shadow_far_lod_bias`, `shadow_min_texels` |
| Ambient light | `sky_occlusion`, `ao`, `bounce` |
| Atmosphere | `mist`, `fog_density`, `fog_falloff`, `time_of_day`, `time_scale` |
| Wet weather | `rain`, `wetness`, `puddles` |
| Glass | `glass_refraction` |
| Anti-aliasing | `taa`, `msaa`, `sharpen`, `render_scale` |
| Image | `bloom`, `exposure`, `exposure_speed`, `tonemap`, `contrast`, `saturation`, `white_balance`, `vignette`, `fov` |

Ranges and defaults: [SETTINGS.md](SETTINGS.md).

## Limits

- One light source, the star. No lamps: emissive entities glow and bloom but do not light their surroundings.
- Indirect light is screen-space: what is off screen does not bounce light, and the effect lags one frame.
- No reflections of the scene in water.
- Clouds are not volumes and cast no shadows.
- TAA can leave faint trails behind thin fast-moving geometry.
- Entities have a colour, not textures or materials; glTF materials are reduced to their base colour.
- On Selene, which has no atmosphere, the sky on the night side may still show a faint grey gradient. This is a
  suspected engine fault, listed in [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
