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
- [Shadow denoiser](#shadow-denoiser)
- [Global illumination](#global-illumination)
- [Textured materials (PBR, up to 8K)](#textured-materials-pbr-up-to-8k)
- [Walls and roofs of buildings](#walls-and-roofs-of-buildings)
- [Local lights (clustered)](#local-lights-clustered)
- [Shadows of local lights](#shadows-of-local-lights)
- [Wet weather and puddles](#wet-weather-and-puddles)
- [Glass and refraction](#glass-and-refraction)
- [Ray-traced reflections](#ray-traced-reflections)
- [Skin, hair and layered materials](#skin-hair-and-layered-materials)
- [Sky occlusion map](#sky-occlusion-map)
- [Ambient occlusion and bounce light](#ambient-occlusion-and-bounce-light)
- [Sky, sun, stars and clouds](#sky-sun-stars-and-clouds)
- [Cloud shadows and light shafts](#cloud-shadows-and-light-shafts)
- [Volumetric mist and fog](#volumetric-mist-and-fog)
- [Lightning](#lightning)
- [Rain and snow](#rain-and-snow)
- [Temporal anti-aliasing](#temporal-anti-aliasing)
- [Upscaling: render scale, TAAU and DLSS](#upscaling-render-scale-taau-and-dlss)
- [Bloom, exposure and tone mapping](#bloom-exposure-and-tone-mapping)
- [HDR output](#hdr-output)
- [Terrain, water, vegetation, grass, entities](#terrain-water-vegetation-grass-entities)
- [Entity clusters (meshlets)](#entity-clusters-meshlets)
- [Screenshots](#screenshots)
- [Settings at a glance](#settings-at-a-glance)
- [Limits](#limits)

## Platform

- **API:** [wgpu](https://wgpu.rs). On Windows it runs on Vulkan or DirectX 12 and chooses one itself. Set the
  environment variable `WGPU_BACKEND` to `dx12` or `vulkan` to force one.
- **Adapter:** the high-performance GPU is requested (the dedicated card on a laptop).
- **Shaders:** WGSL, embedded in the executable at build time. `shaders/common.wgsl` and
  `shaders/lighting.wgsl` are shared by every scene shader; `shaders/planet.wgsl` is the terrain generator.
- **Colour:** the scene is rendered in HDR (16-bit float) and converted for the display in the last pass: to SDR,
  or on an HDR display to scRGB or HDR10 ([HDR output](#hdr-output)).
- **Depth:** reverse-Z with an infinite far plane, which is what lets one depth buffer cover a leaf in front of
  the camera and a moon thousands of kilometres away.
- **Coordinates:** everything on the GPU is relative to the camera ([UNIVERSE.md](UNIVERSE.md#why-f64-and-the-floating-origin)).

## The frame

All passes are recorded into one command buffer per frame (`Renderer::render`).

| # | Pass | What it does |
| --- | --- | --- |
| 1 | Compute | Bakes the sky lookup texture and the cloud shadow map ([Cloud shadows](#cloud-shadows-and-light-shafts)). Marches the clouds at half size. Sorts the local lights into clusters ([Local lights](#local-lights-clustered)). Culls vegetation tiles, then instances, and chooses levels of detail ([VEGETATION.md](VEGETATION.md#culling)). Prepares the grass grid. |
| 2 | Shadow cascades | Depth of terrain, vegetation and entities as seen from the sun, in up to four cascades. Far cascades are not redrawn every frame. |
| 3 | Sky occlusion map | Depth of the vegetation around the camera, seen from straight above. |
| 4 | Main | Depth pre-pass for near vegetation, then near vegetation, far vegetation (impostors), entities, terrain, grass, sky, water, particles, rain and snow. |
| 5 | Shadow denoiser | With ray-traced shadows: one shadow ray a pixel from what the depth buffer saw, accumulated over frames and filtered along surfaces, for the next frame's shading ([below](#shadow-denoiser)). |
| 6 | Glass | Only when see-through glass is in view (`glass_refraction`): the opaque picture is copied, then car glass, the kit's clear glass and glTF `BLEND` materials are drawn over it, then the particles, rain and snow ([Glass and refraction](#glass-and-refraction)). |
| 7 | Hi-Z | Builds a depth pyramid from the finished depth buffer. Next frame's culling uses it to skip hidden vegetation. |
| 8 | Post-processing | Volumetric mist (half resolution) and its composite, TAA or temporal upscaling (or DLSS), screen-space AO and bounce light (used by the next frame), bloom, automatic exposure, tone mapping, grading and sharpening. HUD and console text last. |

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

- **What is in it.** Two top-level acceleration structures, one for the plants and one for the rest, hold:
  - the **terrain**: one bottom-level structure per patch of the ground cache, built from the very vertices that
    are drawn, rebuilt when a patch is worked out again. Every patch the camera or the cascades use is in it, up
    to 40 km away;
  - the **plants** of the tiles within `rt_distance`: one structure per species and size class from its finest
    mesh. Bark, stones and caps are opaque; leaf cards are cut out by the leaf texture as the rays pass through
    them, so the flecks of sun under a tree have the shape of its leaves. Their cut-outs are slid about a little
    with the wind, so the flecks flicker as the crown moves;
  - the **entities**: one structure per mesh, rebuilt whenever an animated model or a soft-body car writes new
    vertices. GPU-skinned characters are rebuilt right after the skinning dispatch in the same frame, so their
    shadows follow the pose (fast-build structures, at most 600,000 vertices of rebuilds a frame, the rest the
    next frame; see [ANIMATION.md](ANIMATION.md#crowds-gpu-skinning-and-level-of-detail)).
- **What it costs the CPU.** wgpu walks every instance slot of a top-level structure on the CPU each time it is
  built (to check it and copy it to the GPU), and the plants are ~95% of the ~15,000 instances. So the structures
  are kept apart and built only when they change: the main one (terrain and entities, a few hundred instances)
  when a terrain or entity structure was rebuilt or something moved, which in flight is nearly every frame, since
  the ground cache works out new patches as the camera moves; the plants' one only when the plants are laid again
  (a tile within reach streams in or out or moves, or the camera has gone 400 m). Each is made only as large as it
  needs (a power of two; slots cost CPU time whether used or not) and made again when it outgrows that. Laying the
  plants again walks every instance of every tile in reach (up to 30 ms in one frame on a 4090 at high), so it runs
  in the background on the frame thread pool while the frames keep tracing the plants' structure as it is; when
  the new list is ready, the structures' frame moves to where the camera was when the lay began and both are
  built in it (a frame or two later; a tile that just streamed in casts its traced shadow that much later). The
  first lay, a re-anchoring of the render frame and a change of `rt_distance` lay them at once. A ray is traced through the main structure first and then through the
  plants' up to what it hit there, so the picture is the same as with one structure. `profile` / `bench` show
  `rt prepare` (and its parts `rt blas setup`, `rt instances`, `rt build record`), `render finish` and
  `render submit` among the CPU timers (`bench` also prints their median and p99). On lavapipe (cruise bench, ~6,900 instances) `rt prepare` went from 7.0 to 0.3 ms and
  `render finish` from 3.9 to 1.1 ms.
- **Binding the structures only where rays are shot.** At each submit wgpu 30 checks every instance's BLAS of a
  TLAS once for every time a bind group holding the TLAS was bound in the frame (one entry per instance, not per
  BLAS), which cost 6.3 ms of `render submit` a frame on a 4090. The globals therefore come in two layouts: the
  full one (bindings 14 and 20 hold the TLASes) for the passes that trace (the main pass, glass, the shadow
  denoiser, the light probe refresh), and one without them (`bgl_globals_lite`, `GLOBALS_TLAS_BINDINGS` in
  renderer.rs) for every other pass: culling, the sky, cloud, shape, gully and ground cache bakes, grass prep, the
  shadow maps and post-processing. A pass that starts tracing must use the full layout and a `bg_main`, `bg_glass`,
  `bg_denoise` or `bg_trace` bind group (pipeline creation fails otherwise). On lavapipe (cruise bench, 320x180,
  `rt_distance` 600, ~27,000 instances) `render submit` went from 11.8 to 1.7 ms. The engine also
  builds with its own copy of wgpu-core (`vendor/wgpu-core`, a few changes, see its `AUTBOT.md`): a TLAS that was
  checked is checked again only after something was built, and building one copies less. With 10,400 instances that
  took a frame's share from 1.7 to 0.05 ms, or from about 6 to 1.6 ms when the TLAS is built. `Rt::prepare` goes along
  last frame's entity list in the same way and looks up only what is new.
- **The ray.** Each pixel sends one ray towards a random point of the sun's disc (`sun_angle`, 0.53° like the
  real Sun). Penumbrae come out as wide as they really are, sharp at contact and wider with distance. The
  [shadow denoiser](#shadow-denoiser) turns the one ray a pixel into a smooth penumbra; without it
  (`rt_denoise: false`) only TAA averages the rays over frames.
- **Distance.** Within `rt_distance` everything casts traced shadows. Beyond, the plants' shadows come from the
  cascades and the terrain's still from rays, so mountains shade valleys at any distance, not only within
  `shadow_distance`. The hand-over is dithered.
- **Left out.** Grass, animals and particles are not in the structure (grass and animals did not cast shadows
  before either). Plants are placed as the vertex shader places them, without wind; the per-stone shapes of loose
  boulders are approximated by their archetype's mesh.
- **Off.** `raytracing: false` uses the cascades with the same contact-hardening blur. `AUTBOT_RAYTRACING=0` at
  start-up keeps ray queries off the GPU entirely (for a driver that misbehaves). The cascades are still drawn
  with ray tracing on: the volumetric mist reads them for its sun shafts.

## Shadow denoiser

`rt_denoise` (on), with ray-traced shadows only (`src/denoise.rs`, `shaders/denoise.wgsl`). One ray a pixel gives
a binary answer, lit or not, so a penumbra is a speckle of lit and unlit pixels that TAA alone has to average,
and a frame without TAA (or a moving camera, where TAA's history is clamped away) shows the grain. The denoiser
works like SVGF (Schied et al. 2017):

1. **Trace.** After the main pass, a compute pass reconstructs each pixel's surface and face normal from the
   depth buffer and traces the same ray `lit()` would (same disc sampling, same bias, same "everything within
   `rt_distance`, terrain beyond" rule).
2. **Accumulate.** The result is blended into a per-pixel history reprojected with last frame's camera (taps
   that saw another surface, judged by view distance, are dropped). The history keeps the mean, the second
   moment and its length, so it knows its own variance; it is clamped to what the 3 x 3 neighbourhood sees now,
   so a shadow that moves or a leaf that sways pulls it along at once instead of leaving a ghost. New rays count
   at least 10% (`denoise.y` in the globals), up to 32 frames.
3. **Filter.** Three a-trous passes (5 x 5 B-spline, steps of 1, 2 and 4 pixels) smooth along surfaces: a
   neighbour counts less the further it is in depth, the more its normal differs, and the more its visibility
   differs relative to the local noise (the variance estimate). Contact shadows and shadow edges on another
   surface stay sharp; the speckle inside a penumbra goes.
4. **Use.** The next frame's `lit()` reprojects the surface it shades into that image and uses the denoised
   visibility where a tap saw the same surface; where none did (a surface just uncovered, the edge of the screen,
   after a cut) it traces its own ray as before. So the shadows of moving things are one frame late, and newly
   uncovered ground starts grainy and clears within a few frames.

The forward renderer has no visibility buffer before shading, which is why the denoised result is used one frame
later instead of the same frame; a deferred visibility pass would need a full depth pre-pass of every material.
The rays traced are about the same as before (one a pixel in the compute pass; `lit()` now traces only where the
history misses, and no longer for every overdrawn fragment). Five 16-bit RGBA images at the internal resolution.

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
  traced. What it adds above 1 is grey light at the brightness of the traced bounce, not more of the bounce's own
  colour: multiplying the colour doubled the green of the leaves and the grass and turned skin and pale clothes in
  a wood grey-green. `AUTBOT_GI_DEBUG=1` shows the probe light alone (red where none reaches), `=2` the estimate it replaces.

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
  is 8K), within `texture_budget` MB of GPU memory, counted at their compressed size. DDS files load from their own
  mip level of the right size. The presets set both (high 4K and 2 GB, ultra 8K and 4 GB). Changing
  `texture_size` or `texture_compression` reloads every texture.
- **Block compression** (`texture_compression`, on). Where the GPU takes BC formats (desktop Vulkan, DirectX 12
  and Metal on Macs that have them; the log says `available, BC compressed`), textures stay compressed on the GPU:

  | Map | Format | 8K with mips |
  | --- | --- | --- |
  | base colour, emissive, glTF metallic-roughness | BC7 (sRGB for colour; BC3 for a map with alpha larger than 2048 x 2048, which BC7 encodes too slowly) | 85 MB |
  | normal | BC5 (x and y; the shader rebuilds z) | 85 MB |
  | roughness, metal (BeamNG), occlusion | BC4 | 43 MB |
  | anything, without BC | RGBA8 | 341 MB |

  A DDS file already in BC1, BC2, BC3, BC4, BC5 or BC7 with a full mip chain goes up as it is, sliced from the
  file with no decoding. Everything else (PNG, JPG, glTF images, DDS files without mips or in other formats) is
  decoded and encoded on the textures thread with `block_compression`'s CPU encoders (a pure Rust port of
  Intel's ISPC kernels, so it builds on Windows with MSVC and MinGW, Linux and macOS), in their fastest modes,
  using up to three threads of its own (never rayon's pool, which the frame uses). Encoded chains are kept in
  `cache/pbr/` in the game's folder under a hash of the source bytes, the map's role, `texture_size`, the
  compression and the encoder version: the next load reads them back instead of encoding
  (`AUTBOT_TEXTURE_CACHE=0` turns the cache off, `AUTBOT_CACHE_DIR` moves it, `AUTBOT_TEXTURE_CACHE_MB` caps it,
  8 GB by default; the files used longest ago go first). GPUs without BC formats keep RGBA8.
- **Mip streaming** (`texture_streaming`, on). A new texture first gets its levels of 256 px and below (a few
  hundred KB at most, from the DDS, the cache, or a small copy encoded in milliseconds), so a model is textured
  within a frame or two of loading; its full chain is encoded afterwards, behind every new texture's small
  levels. Then larger levels go up one level at a time, the largest last, in order of the size on screen of the
  models using them (every fourth frame the renderer notes which textured materials the entities in view use and
  how many pixels tall they are). Each texture's level is planned within the budget (`texcodec::plan_targets`):
  every texture keeps its small levels; then, a level at a time round all textures, each rises towards the level
  its model's size on screen needs (about two texels per pixel), most visible first; then, while room is left,
  towards `texture_size`. A texture not seen for three seconds needs only its small levels, so when the budget is
  short its top levels are the ones dropped. A texture gaining or losing levels is made again at its new size,
  the levels it keeps copied over on the GPU, and its view swapped in the bind group; larger levels are read back
  from the DDS bytes, the disk cache or memory. With `texture_streaming` off each texture's levels go up all at
  once (still within the budget). Until a texture is on the GPU the model is drawn with the colours baked into
  its vertices (as every model was before), so nothing is ever blank: it sharpens as its levels arrive (at most
  96 MB a frame).
- **Measuring.** `get_state` has `render.textures` (registered, on the GPU, MB, largest side on the GPU) and
  `render.texture_stream`: `compression`, `mb` and `mb_uncompressed` (the same levels as RGBA8), `formats`,
  `at_target` and `streaming_in`, `encoding`, `cache_hits`, `dds_direct`, `encoded` and `encode_seconds`, and
  times in seconds from a model's first texture registration: `first_ready_s`, `all_ready_s` (small levels of
  every texture ready), `full_ready_s` (every full chain ready), `first_textured_s`, `all_textured_s` and
  `last_upload_s` (handed to the GPU; a headless engine draws frames only for screenshots). `autbot shot`
  prints the same.
- **Limits.** 1024 textures and 4096 materials in all. Metals keep the engine's grey reflection (their colour
  goes into the diffuse). Textures on a second uv set and texture transforms are left out. Materials with
  `alphaMode: BLEND` are see-through, drawn in the glass pass ([Glass and refraction](#glass-and-refraction)).
  The ground and the plants keep their procedural textures. `AUTBOT_PBR=0` turns the feature off.

### Next: full virtual texturing

Mip streaming keeps whole levels per texture: a car seen from one side still has the other side's texels on the
GPU, and an 8K map seen close up needs its whole 64 MB top level. Feedback-driven virtual texturing would keep
only the pages (tiles of 128 x 128 texels) that the screen samples:

1. **Page table and physical cache.** One large atlas texture of pages per format (BC7, BC5, BC4), e.g. 16384 x
   16384 (256 MB in BC7) of 136 x 136 texel pages (128 plus a 4-texel border for filtering), and per texture a
   small page table (one texel per page per mip, R32Uint: atlas slot) in place of the binding array. The shader
   turns uv and the mip it samples into a page-table lookup, then samples the atlas (borders give bilinear and
   anisotropic filtering within a page; trilinear needs two lookups).
2. **Feedback pass.** The entity shader writes, at low resolution (an eighth of the screen, or one pixel in 16
   by a dither), the texture, page x, y and mip it wants into a feedback buffer, read back two or three frames
   late (`map_async`, never waited on).
3. **Residency.** On the CPU the requested pages are counted and sorted (coarse mips first, then by how many
   pixels asked); missing pages are read from a page file prepared on first load (the cache already keeps the
   encoded chains: they would be cut into bordered pages once) and copied into free atlas slots; the pages
   asked for least recently are evicted. Page tables point at the nearest coarser resident page meanwhile, so
   nothing is ever missing, only blurrier for a few frames.
4. **Costs.** Two dependent texture reads per sample, page borders (about 13% more memory at 128 px pages), the
   feedback pass and its readback latency. Pages stay BC-compressed, so no transcoding. wgpu has no sparse
   (tiled) resources, so the atlas and page table approach is the portable one.
## Walls and roofs of buildings

The building kit's materials (`shaders/entity.wgsl`: `brick`, `ashlar`, `rubble`, `plaster`, `siding`, `wood`, `paint`,
`concrete`, `tiles`, `slate`, `thatch`, `metal` ...) work out their own layout (bricks, courses, boards) from UVs in metres,
and take the grain from a texture array.

- **Surfaces** (`src/surftex.rs`): 21 layers of 1024 x 1024 made at the first start and kept in the texture cache with
  the leaves (`src/vegtex_gpu.rs`). `wall_tex_a` holds tint and height, `wall_tex_b` slope, roughness and occlusion (group 0,
  bindings 30 to 32). `surf(layer, metres)` reads one; `S_GRIME` is a mask for stains, runs, moss and faults.
- **Photo scans** (`assets/scans/walls`, all CC0, listed in `assets/scans/SOURCES.json`): plaster, concrete, timber, thatch,
  three stone walls and 64 single bricks. `brick` lays each brick from one of the 64 (`brick_face`; new, reclaimed or
  hand-made by the wall's age), so any bond can be laid and nothing repeats. `rubble` lets two places of a photographed
  wall take turns and joins them in the mortar between the stones. The scans hold tints: the colour comes from the rules.
  `tools/scans/pack.py` packs a scan, `tools/scans/walls.py` cuts out the bricks and the thatch.
- **A new layer:** add its constant and `TILE_M` entry in `src/surftex.rs` and the same constant in `entity.wgsl` (a test
  compares them).
- **Joints** are filtered by the share of a pixel they cover (`covers`), so walls do not shimmer far away, and shade
  their own edges from the sun (`sun_shift`, `lap_sun`).
- **Weather** (`weather`): soot, runs, damp and moss, stronger on some buildings than on others (`g_age`, from the
  colour). A strip of wall under a sill has the tag `SILL_STAIN` (`src/architect/kit_building.rs`) and gets streaks.
- **The street in office glass** (`facing_houses`): coated glass (offices, by the tint of their panes, and the drawn towers)
  reflects a tenth to a fifth of what falls on it. Where no ray finds the real surroundings it mirrors a made-up row of houses
  24 m away with a taller one behind it, lit by the real sun and sky; above their roofs, the sky. The rooms behind are
  offices (`office_room`).
- Glass marked `show: 5` (`Kb::show`) looks into an entrance hall (`hall_room`): one room behind all the panes of a front,
  with lifts, a desk, columns, seats and plants on planes at set depths. A pane lower than 1.6 m is the light over the doors.
- **Shops** (`shop_room`): the panes a shop has side by side carry which pane of how many they are (`Kb::shop_pane`), so all
  look into one room. It goes from the glass inwards and stops at the first thing met; `shelf_goods` and `clothes_rail`
  draw stock on any plane. `Kb::show` says what is sold, `LETS` (signs.rs) who may rent it.
- **Rooms** (`glass_room`): the ray goes on behind the pane into a box with furniture, cloth and goods; the sun is cast
  through the opening on its floor and walls. No geometry is drawn for it.
- Try a change without compiling: `AUTBOT_SHADER_DIR=<folder>`. Pictures of fronts in several towns:
  `tools/shoot_fronts.py`.

## Local lights (clustered)

Lamps, street lights, signs, torches, fires, explosions and the lamps of entities are point and spot lights
(`src/lights.rs`, [LIGHTS.md](LIGHTS.md)). Up to `max_lights` of them shade a frame (4096 at most; the presets set
512 to 4096), those whose reach comes nearest the camera first, so a city at night can have thousands lit at once.

- **Clusters.** Each frame a compute pass (`shaders/light_clusters.wgsl`, one workgroup per screen tile) cuts the
  view into 16 x 9 screen tiles by 24 depth slices (slice 0 up to 2 m, then each about 1.39 times deeper than the
  last, the last from 3 km to infinity): 3456 clusters. It gathers the lights whose sphere of reach touches each
  tile, keeping their order (nearest first, at most 2048 a tile), and then for each slice those that reach into it,
  and writes per cluster an offset and a count into one list of light indices (262,144 entries for the frame).
- **Shading.** `local_lights` in `shaders/lighting.wgsl` projects the point being lit with the same view-projection,
  finds its cluster and loops over that cluster's lights only. Every pass that calls `lit()` (terrain, plants, grass,
  entities, particles) finds the cluster from the point's position, not from its pixel, so passes drawn at another
  size agree. A point outside the view, or every point with `clustered_lights` off, loops over the 64 nearest
  lights as before.
- **Buffer.** One read-only storage buffer at group 0 binding 11 holds the counts, the view-projection, the lights,
  the cluster grid and the index list (about 1.3 MB); the compute pass has its own writable binding of it.
  `lights::bin` is the same binning on the CPU; the tests check that no light that reaches a point is missing from
  its cluster and that the GPU's clusters match the CPU's.
- **Cost.** A pixel loops over the lights of its cluster: in a town of 3000 scattered lights (2 to 27 m reach),
  the tests measure 8 to 9 per point on average instead of 3000. The binning pass is one dispatch of 144
  workgroups (about 1 ms on lavapipe, the CPU rasteriser).
- **Street lamps.** A wide spot that reaches far (a street lamp) throws its light sideways as a real lens does: the
  road halfway to the next lamp is about as bright as under one, and little falls on the lamp's own post.
- **Lamps from afar.** Past some 60 m a lamp's lens is smaller than a pixel and used to vanish. `vs_glare` in
  `shaders/particle.wgsl` draws one small disc per light, as bright as the lens is over the pixels it is spread on, and
  the bloom gives it its glow. One draw call, two triangles a light.
- **Limits.** Shadows: see [Shadows of local lights](#shadows-of-local-lights). Lights do not cross bodies. A cluster holding thousands of large
  lights (a few hundred overlapping at one spot) is still slow to shade.

## Shadows of local lights

Lights with `shadows` on (lights.rs; the presets but `candle` and `neon`, fires and explosions, not vehicle lamps) cast
shadows when the `local_shadows` setting is on (the default). `src/local_shadows.rs` and `local_shadow` in
`shaders/lighting.wgsl`. Each frame the renderer picks one of two ways (`Globals::lshadow.x`, and `get_state`
`render.local_shadows.mode`):

- **Rays** (a GPU with ray queries, `raytracing` on, the TLASes built this frame). While `local_lights` sums the
  lights of a pixel's cluster it keeps apart the shadow-casting ones that light the pixel most, at most
  `local_shadow_lights` (0 to 8, default 4; low 1, medium 2, high 4, ultra 8): a light that falls out of that short
  list lights the pixel unshadowed. Each kept light gets one ray (`rt_local_visibility` in `shaders/rt.wgsl`) from the
  point, pushed off its surface, to a random point of a disc as wide as the light's `size` facing the point, through
  both TLASes (`rt_occluded`: the ground and the entities, then the plants with their leaf cards cut out by texture,
  as the sun's rays). The penumbra is as wide as the light makes it; TAA averages the rays over frames (the shadow
  denoiser is the sun's only). Within 20 m of the camera a light that looks large from the point (a hearth, a campfire:
  size over distance above 0.03) gets 3 rays spread evenly over its disc, and 3 more where those do not agree, else its
  wide penumbra crawls with grain; only the first of them tests the plants, and in a furnished room none does. The ray stops 0.15 m (or 1.5 times the light's size) short of the light, so the bulb,
  lamp head or lantern the light sits in does not shadow it. Only passes that bind the TLASes trace (main, glass,
  GI); the stub in lighting.wgsl returns "no answer" elsewhere.
- **Shadow maps** (every other GPU, or `raytracing` off). The nearest shadow-casting lights whose reach touches the
  view, at most `local_shadow_maps` (0 to 8, default 4, the same per preset), get maps in one depth texture array of
  8 x 6 layers of 512 x 512 (48 MB, made the first time a frame needs it): six cube faces for a point light (or a spot
  wider than 150 degrees), one perspective map just wider than the cone for a spot (a 120-degree street light takes
  one). The faces are drawn after the sun's cascades with the cascades' depth pipelines: the entities whose bounds
  touch the face and the light's reach (roads and paving left out: they lie on the ground they would shadow) and the
  ground of the nearest sun cascade from the ground cache (not into a face that looks up). Plants do not cast.
  `Planner` keeps each light in its slot from frame to frame and draws a light's faces again only when it moves, when
  the entities in its reach move or change (a fingerprint of their meshes and places relative to the light), or every
  60 frames, at most 12 faces a frame; a light whose maps are not all drawn yet lights unshadowed. The lookup works the
  face and its axes out from the direction (`ls_face`, `ls_axes`; the tests check that the matrices the faces are
  drawn with put every point where the shader looks), offsets the point two texels along its normal and takes four
  rotated comparison taps, wider for a larger light.
- **Cost on lavapipe** (the CPU rasteriser, 960 x 540, low preset with `local_shadow_lights` and `local_shadow_maps`
  at 4, a night street of three street lights, a lamp and nine props, 12 frames): rays 2,132 to 2,276 ms a frame
  (+7 %); shadow maps with nothing moving 543 to 553 ms (+2 %). The frame that draws all nine faces (three spots and a
  lamp's six) showed about 110 ms in the `local shadows` GPU timer, mostly the ground. With rays the cost grows with
  the pixels lit by shadow-casting lights times `local_shadow_lights`; with maps with the faces redrawn (none in a
  still scene, at most 12 a frame).
- **Limits.** With rays, only the brightest few lights at a pixel are shadowed. With maps, only the nearest few
  lights; no plant shadows; the ground casts only within the nearest sun cascade; edges are a fixed few texels soft
  (not contact-hardening); maps of an animated mesh can lag up to 60 frames unless its transform changes. A light
  enclosed by a closed mesh is shadowed by it beyond 0.15 m; set `shadows: false` on such lights (vehicle lamps are).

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
- **Snow that lies.** While it snows the engine adds to a depth of snow in real seconds (`Snowpack` in `src/weather.rs`):
  heavy snowfall lays two centimetres a minute, much faster than nature, so the ground turns white in patches within a
  minute and whole within a few. It settles towards 45 cm. Where it is not freezing it melts once the snowfall stops, over
  a quarter of an hour or more under a grey sky and much faster in sun and rain, turning grey and wet on the way; the
  water wets the ground. Streets have a depth of their own: tyres and salt keep it low and it goes first. `snow_speed`
  scales all this, `skip_time` moves it on, scenes and save games keep it, and `get_sky` shows it (`snow_lying`).
  A scene that starts in snowfall starts covered.
- **What it lies on.** `lit` in `shaders/lighting.wgsl` lays it on whatever faces the sky and is open to it, in patches while
  it is thin; it hides the gloss and joints of what is under it. The terrain draws it with its own snow material and is
  raised by its depth (`snow_lift`, up to 16 cm, not on graded ground). On streets (`street_snow` in `shaders/entity.wgsl`)
  wheels keep tracks bare and wet, and the crown and the kerb stay white. A car that drives and a person who walks lose
  most of theirs, a parked car is covered. Streets under snow have less grip.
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
  puddle where they stand. Without ray tracing the sky shows there instead. With `rt_reflections` on (GPUs that ray
  trace) puddles, wet streets and every other glossy surface trace their reflection instead: see
  [Ray-traced reflections](#ray-traced-reflections).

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

## Ray-traced reflections

![A car on a rain-wet street with rt_reflections off (left) and on (right): the puddles round the car mirror it instead of the sky](images/rt_reflections_car.jpg)

On GPUs that ray trace, glossy surfaces near the camera mirror the scene along a traced ray (`rt_reflections`, on;
`rt_reflection` in `shaders/rt.wgsl`, called from `lit()` in `shaders/lighting.wgsl` and from `water.wgsl`). This
covers wet streets and stone, puddles, glass (car windows, shop windows, bus shelters), car paint and its clear
coat, metal, polished floors and water. Elsewhere, and with the setting off, nothing changes: puddles and water
use the screen-space reflection and other surfaces reflect the sky.

- **Which surfaces.** Every surface shaded by `lit()` whose own roughness (before rain smooths it) is below
  `rt_reflection_roughness` (0.35; fading in from 0.7 of it), within `rt_reflection_distance` of the camera
  (150 m on high; the presets set it, fading over the last quarter). A clear coat counts by its own roughness, so
  car paint mirrors the street even where the paint under it is rough. Leaves, needles and grass blades keep the
  sky, and so do the plants' and the grass's whole modules (bark, rocks, animals: the code is compiled out of
  them, `RT_REFLECT` in `lighting.wgsl`). Water traces with the same distance limit.
- **Wet surfaces: the film of water.** Rain does not make brick, turf or a painted window frame glossy enough to
  trace. A wet surface traces through the film of water on it instead (`rt_refl_film` in `lighting.wgsl`; CPU mirror
  and tests in `raytrace.rs refl_film`): its share of the reflection is how far the rain has smoothed it (`film` in
  `lit()`), times how well the material holds a film (`g_film`: 1 for roads, paving, roofs, metal and glass, 0.7 for
  dirt, 0.35 for brick, plaster, stone, siding and timber, 0.1 for turf, green roofs, crops, hedges and thatch; on the
  terrain 0.1 on grass rising to 0.8 on bare soil and rock, less on sand), and only on level faces (`face_up` 0.55 to
  0.9: rain runs off walls, frames and embankments). The film's ray is spread as a surface of roughness 0.12
  (`RT_FILM_ROUGH`), sharper than the wet surface's own, so lamps make streaks in a wet street. The traced light only
  replaces the sky that share of the reflection would have shown and keeps that reflection's Fresnel weight
  (`env_brdf` of the wet surface), so the energy is what the sky reflection had: a wet road mirrors the buildings
  strongly at a grazing angle and hardly when seen from above, wet turf gets a faint sheen and walls none. Before
  this, glossiness was judged after the rain: a wet asphalt street (about 0.39) fell just above the limit and kept
  the sky, while turf and painted frames near 0.3 traced at full weight.
- **Debugging.** `AUTBOT_GI_DEBUG=3` replaces each lit surface by what its reflection did: red the traced weight,
  green where the hit came from last frame's picture, blue where it was shaded from its kind; grey surfaces do not
  trace (a puddle that only uses the screen path shows bluish).
- **One ray a pixel.** The ray leaves along the mirror direction turned by a GGX half vector drawn for that pixel
  and frame (`rt_refl_dir`), so a rough surface's reflection is a blur once TAA has averaged a few frames and a
  smooth one (puddle, glass, coat) stays sharp. There is no separate reflection denoiser: TAA is the temporal filter,
  and the roughness limit keeps the lobes narrow enough for it. The ray goes through the main acceleration structure
  (ground and entities, solid) and then the plants' one up to that hit, the leaf cards cut out by their texture
  (`rt_reflection_plants`, on). The plants take two any-hit queries (the second short of the first hit), which
  come to the nearest leaf or close to it: a closest-hit query that tests the leaf cards crashed lavapipe in a
  fragment shader (as it had for the puddles' `rt_reflect`), and so did any-hit queries in a loop.
- **The ground near the surface.** The ground in the acceleration structure is a coarser cut of the drawn one and
  stands a few centimetres to decimetres above it in places, so a ray leaving a puddle at a low angle met it within a
  metre or two and mirrored the grass beside the puddle. From a surface (not from water) the ground only stops the
  ray once the ray has risen 0.4 m (plus 0.5 % of the distance) over its start; an earlier ground hit is passed.
- **What the ray hits.** If last frame's picture shows the very point hit (reprojected, and the depth stored there is
  that point's within 2 % + 20 cm), its colour is taken from the picture: what is on screen reflects fully shaded,
  with its lamps, shadows, textures and fog. Otherwise (off screen, behind something, the far side of a car) the
  point is shaded from its kind: the ground a plain earth colour (sand within 2.5 m of the water, snow when it
  lies, darker when wet), an entity the mean colour of its mesh's solid parts tinted by its own colour, with its glow
  (packed into the free bits of its instance's custom data, `raytrace.rs ent_custom`), a plant its leaf texture or bark
  brown. Where the GPU can tell which triangle was hit (`EXPERIMENTAL_RAY_HIT_VERTEX_RETURN`: RTX cards and lavapipe),
  the true face is lit, and a building shows its rows of windows: panes that mirror the sky by day and lit rooms by night
  (`rt_entity_look`). Before that every wall in a mirror was lit from a guessed direction, and tower glass showed
  blotches like a map instead of the street. All of it is lit by the light probes (or the sky's estimate) and by the
  sun unless a second ray finds the point in shadow.
- **Misses and the screen.** Where the traced ray escapes, `lit()` still tries the screen-space march
  (`reflect_scene`) along the same direction, which finds what lies outside the acceleration structure (far hills,
  plants beyond the ray tracer's reach, entities over the ray tracer's budget); where that also fails, the sky. So on these
  GPUs ray tracing comes first and the screen fills in, the other way round from the puddle path without it: the
  traced hit is exact (the screen march takes 20 coarse steps and guesses thickness, so it misses thin things and
  finds false hits behind objects) and still uses the screen's fully lit colour wherever that is the true hit.
- **Water.** Lakes and the sea take the traced reflection within the distance (no longer only last frame's picture),
  so the far side of a boat or the trees behind the camera show in them, and the steep faces of a swell mirror
  correctly (the screen march is still faded out there). Beyond the distance water uses the screen march as before.
- **Cost.** One ray per glossy pixel within the distance, plus a shadow ray for hits off screen in sunlight, plus up
  to three more where plants or the near ground are crossed. Lavapipe (software Vulkan, 960 x 540, low preset, mean of
  two alternating 8-frame runs each): a rainy town street 996 ms off against 1,009 ms on (within noise); the same
  street with a car filling the view (paint, glass, puddles) 1,259 against 1,458 ms (+16 %, the entity pass 160 to
  231 ms); a sea shore, one run each, 1,044 against 1,352 ms. Not yet measured on a hardware ray tracing GPU.
- **Limits.** Off-screen hits are shaded plainly (no textures, no local lights, one colour per entity mesh
  and one pattern of windows for every building). The ground off screen is not the ground's own material.
  Reflections of reflections come only from the screen. Clear glass is not in the acceleration structure, so a
  reflection sees through windows into the room or car behind. Reflections lag fast-moving things by a frame where
  they come from the screen.

## Skin, hair and layered materials

![A head and hair against the sun with the shading models off (left) and on (right)](images/skin_hair_backlit.jpg)

Characters and props can have their own shading models, chosen per material, inside the one `lit()`
(`shaders/lighting.wgsl`: `Surface::shade` says which, `skin_diffuse`, `hair_spec` and `lit_layers` do the work).
Each has a setting, all on by default; off, such materials are shaded as before.

**Which materials.** A glTF material (`gltf_shading` in `src/scene.rs`; the `gltf` crate's `extensions` feature
keeps the extensions it does not parse, and they are read from the material's JSON):

| Model | From the extension | Or a name containing |
| --- | --- | --- |
| Skin | `KHR_materials_diffuse_transmission` (factor above 0: the colour tints how far each channel scatters, the factor is the strength); `KHR_materials_volume`'s `attenuationColor` sets the scattering lengths of a skin material | `skin` |
| Hair | `KHR_materials_anisotropy` on a material that is not a metal (brushed metal keeps the standard model): strength, and the rotation turns the strand direction | `hair`, `fur`, `beard`, `eyebrow`, `lash` |
| Clear coat | `KHR_materials_clearcoat` (`clearcoatFactor`, `clearcoatRoughnessFactor`) | `car_paint`, `carpaint`, `clearcoat` |
| Sheen | `KHR_materials_sheen` (`sheenColorFactor`, `sheenRoughnessFactor`) | `velvet`, `fabric`, `cloth` |

Skin and hair are exclusive; a clear coat and a sheen can go on any material. The models travel in the textured
material table (`pbr.rs` `GpuMaterial`: `tex2.w` the model, `ext`, `layer`, `sheen`), so a material with a model is
registered even without textures or uvs. BeamNG car paint that has maps gets a clear coat too, and vehicles'
glossy paint drawn from vertex colours (material 59) as well.

Any entity, primitives included, can be given a model for its plain materials through its `data`:
`{"shading": "skin" | "hair" | "fur" | "cloth" | "velvet" | "clearcoat" | "car_paint" | "metal" | "iridescent", "shading_strength": 1,
"dirt": 0..1}` (`Entity::shade`, the `Ent.shade` of `entity.wgsl`). A glTF material's own model wins over it.

- **Skin** (`skin_sss`). Pre-integrated subsurface scattering in the forward pass (after Penner): the diffuse term
  is the light scattered under the skin over a sphere of the surface's curvature, fitted per channel as a wrapped
  Lambert whose wrap grows with the curvature (from the screen derivatives of the normal) and the channel's
  scattering length (red 1, green 0.37, blue 0.18). Small, curved parts (nose, ears, lips, the neck's edge) get a
  red terminator; a broad cheek hardly changes. Shadow edges are reddened the same way, within the penumbra only. Two specular lobes (the
  skin's own and a sharper oily one, f0 0.028), dimmed by the occlusion of the point (Lagarde), so nostrils, sockets
  and the corners of the mouth do not shine. The shine sees the pores' full relief, the light under the skin 45 % of
  it. Fine hairs catch light at the silhouette. Generated people carry maps of their own for this
  (`skin_close` in `entity.wgsl`); other skin materials are shaded without them. **Transmission:** where the point is in the sun's shadow, the
  shadow map's depth says how much of the body lies between it and the sun (`shadow_gap`, metres past the first
  surface the sun meets); light that crosses it is attenuated per channel by Beer-Lambert over a quarter of the
  scattering lengths, so an ear (6-7 mm) against the sun glows red and a head (15 cm) stays dark. Lamps wrap a
  little further round skin.
- **Eyes** of generated people (`SHADE_EYE`, `eye_close`). One surface with an analytic cornea: the view ray is bent at
  the cornea and meets a flat iris 2.4 mm behind it; the shine is the cornea's (roughness 0.045) and runs into the tear
  film over the white; the sky's catchlight is a small spot placed towards the sun's side.
- **Hair** (`hair_shading`). Kajiya-Kay with Marschner's two shifted highlights along the strand direction: a white
  primary (R) shifted to the tip and a broader secondary (TRT) coloured by the hair, shifted to the root; the
  diffuse wraps a quarter round; light through the hair against the sun (TT) by the same shadow-map gap. The
  strand direction is the texture's v axis (hair cards run root to tip along v), turned by the anisotropy rotation;
  without usable uvs it is down the entity's up axis. Hair cards are cut out by a **dither of their alpha** that
  changes every frame (interleaved gradient noise), which TAA averages into soft strands: an alpha-tested (`MASK`)
  card dithers round its cut-off, and a hair material with `alphaMode: BLEND` is drawn opaque with a stochastic
  cut-out instead of in the glass pass (no sorting). Generated people's hair (`extras.strands` on the material) also
  shifts each strand's highlight a little by its own number and shades the diffuse part by the angle between strand and
  sun, so the highlight breaks up into strands.
- **Clear coat** (`material_layers`). A second, smooth GGX lobe over the base with its own reflection of the sky;
  the base underneath loses what the coat's Fresnel reflects.
- **Metal and thin films** (`g_metal` in `lighting.wgsl`). What a metal mirrors head on has the metal's colour, and turns
  white towards a grazing angle: gold, copper, brass and coloured metallic car paint. Entities take it from their colour with
  `"shading": "metal"` (strength 1 satin, 2 and more a mirror), glTF materials from their metallic factor and map.
  `"iridescent"`, `KHR_materials_iridescence`, one metallic car paint in four, coated office glass and oil on puddles add
  the interference colours of a thin film (`thin_film`), which shift with the angle of view.
  Without ray tracing polished things mirror the ground they rest on, with their own shadow, and made-up houses and trees
  round them, as cars do (`g_street`, `g_high`, `g_stature`; the foot is taken from the entity's scale).
- **Sheen** (`material_layers`). Estevez and Kulla's "Charlie" distribution with Neubelt's visibility, plus a share
  of the ambient light at grazing angles: velvet and cloth light up at the rim. The base loses up to a fifth.
- **Dirt and wet** (`material_layers`). An entity's `dirt` lays dust and grime in patches from noise in its own
  frame, gathering low down; it hides the clear coat and the sheen. Wetness (`Globals.wet`, see
  [Wet weather](#wet-weather-and-puddles)) then works on the layers as on everything else: the rough, porous dirt
  darkens to mud and takes a film of water, a wet cloth loses its sheen (by 85 % when soaked), skin and hair get
  the glossy film, and a clear coat keeps its gloss.

**Test models.** `tools/make_shading_assets.py` writes four small self-contained glTF files into
`assets/shading/`: `head.gltf` (a 23 cm head with a nose and 7 mm thick ears, `KHR_materials_diffuse_transmission`),
`hair.gltf` (an untextured scalp cap and 40-odd alpha-tested hair cards with a strand texture), `carpaint.gltf`
(red metallic paint under `KHR_materials_clearcoat`) and `cloth.gltf` (a folded velvet sheet,
`KHR_materials_sheen`). The import tests load them, and `tools/shading_demo_shots.py` takes the before/after
shots (a bust against the sun and from the side, an ear against the sun, the props dry and wet) from an engine
running headless.

**Cost.** Nothing for other surfaces beyond a few uniform branches in `lit()`. Skin and hair in shadow read four
shadow-map texels for the transmission; hair adds two specular lobes and skips GGX; layers add one GGX lobe
(coat) or one sheen lobe. The entity shader works out the curvature from screen derivatives for every pixel (two
`fwidth`s).

**Limits.** The glTF models need texture arrays (`pbr.rs` `supported`); on GPUs without them glTF materials are
shaded as before (entity `data` shading works everywhere). The extensions' textures (clear coat, sheen, thickness,
anisotropy direction maps) are not read: their factors hold across the material. The clear coat shares the base's
normal. The skin's scattering is pre-integrated, not screen-space: it cannot carry light across a shadow edge
from a lit neighbour further than the curvature fit allows. Transmission is limited to thin, strongly curved parts (from about 18/m), and a shaded point is taken to lie at
least 5 mm into the skin. It uses the shadow map, whose texels (a few
centimetres in the nearest cascade at low quality) are coarser than an ear, and counts air between two parts of
a body as matter; it is absent beyond the cascades. The dithered hair needs TAA (`taa` on) to look soft; without it
the cut-outs are noisy (and a screenshot taken a few frames after a change still shows some grain). Hair cards are culled on their back faces like other entities, so cards need both faces
modelled. Cut-outs do not shape shadows (the entity shadow pass draws whole triangles).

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
  trunk, the inside of a bush, the foot of a wall): the highest horizon to both sides of the point along two lines through
  it, out to 2.5 m close by and 10 m far off, turned from pixel to pixel and frame to frame
- **bounce light:** light reflected from nearby lit surfaces, so a sunlit trunk tints the ground beside it

The result is stored and used by the *next* frame's shading, reprojected to where each surface has moved. This
feedback loop costs one pass and gives every material indirect light.

Settings: `ao` (0 to 2), `bounce` (0 to 4).

## Sky, sun, stars and clouds

`src/skyatmo.rs`, `shaders/sky.wgsl`, `cloud_march` in `shaders/lighting.wgsl`

![Before (left) and after (right): noon, golden hour, sunset, overcast](images/rendering/sky_before_after.jpg)

- **Sky lookup:** the air scatters sunlight once in the shader and every further time through two small tables made
  at start-up (Hillaire 2020): how much sunlight reaches any height at any sun angle, and what all the later bounces
  add. Ozone is in it, which is what keeps the zenith blue after sunset. The result is a 256 x 128 texture made every
  frame. The sun that lights the ground is coloured by the same air, so sky and sunlight agree at every hour.
- **Sky with its clouds:** a second 256 x 128 map holds the sky as it looks with the clouds in it, a sixteenth of it
  renewed each frame. Reflections in water, puddles and glossy surfaces read it.
- **Sky light:** that map is summed over every direction into a 32 x 16 map of the light a surface receives by the way
  it faces. All ambient light is one read of it: under a grey sky it is grey and even, at sunset the side towards the
  glow is warm and the other blue. The light probes' escaping rays read the sky with its clouds too.
- **Sun:** its direction comes from the positions and rotations of the bodies, so day and night depend on where
  you are on which planet. Its colour reddens near the horizon.
- **Atmosphere strength** is a property of each body (`atmosphere`, 0 to 1): Selene has none and a black sky.
- **Stars** are fixed to the star system and appear when the sky is dark.
- **Night:** the light comes from the moon or planet that is really in the sky (`Engine::moonlight`): from where it
  stands, by its phase, its size and any eclipse. With none up only starlight is left (6% of a full moon, more than in
  nature, where the eye makes up for it). `get_sky` lists the phases. After dark, exposure by area reaches further into
  the shadows, so moonlit land reads as land while the sky stays a night sky.
  ![A hill at 23:00 before and after, by moon phase](images/rendering/night_moon.jpg)
- **Towns at night:** `architect::agent::city_light` says how much of a lit town lies round the camera (the people of the
  built plans near it, from the years of electric light on). It lights the haze over the town a dull orange grey, hides
  all but the brightest stars, fills the shade with warm grey instead of moonlit blue and dims the moon against the lamps.
  Clouds over it are lit from below, dull orange and lighter than the sky behind them, and lit windows are drawn out in
  rippled water.
- **The horizon** is pale, as on Earth. A planet of 320 km has far less air along the line of sight, so `bake` in `sky.wgsl`
  whitens the lowest degrees by hand on small bodies.
- **Shade by day** is a cool grey, not the navy of the sky that lights it: most of the blue is taken out in `lit()`, as
  the eye and a camera's white balance do.
- **Other bodies** (the moon, the other planet, the star) are drawn as lit spheres at their real positions.
- **Clouds:** a cumulus layer (1.9 to 4.3 km up), marched along each view ray through a tiling 3D noise (Perlin-Worley,
  128^3, plus a 64^3 detail noise for the edges). The noise is ranked, so `cloud_cover` is the share of sky covered. Light
  is five steps towards the sun with three orders of scattering, which gives bright edges, dark bases and a silver
  lining. High thin cirrus lies at 9 km, in straight streaks along one wind. Clouds are seen from the ground, flown through and looked down on, and cast
  shadows on everything below them ([Cloud shadows](#cloud-shadows-and-light-shafts)).
  The march runs in a compute pass at half the picture's width and height (`src/sky_clouds.rs`, `clouds_half` in
  `shaders/sky.wgsl`). Each half-size pixel marches the ray of one of its four full-size pixels, a different one each
  frame, so the anti-aliasing gathers them all. Pixels that last frame's depth pyramid shows to be behind the ground or
  the woods are skipped. The sky pass blends the sixteen nearest half-size pixels with a small tent filter (rays that graze
  a cloud's edge meet it by chance: their mean is its soft edge, one alone is speckle), and marches the clouds itself
  where one of the nearest four was skipped. The sky's colour, the stars, the cirrus and the far cloud deck are worked out at full size.

![Cloud edges without the filter (left) and with it (right)](images/rendering/cloud_edges_before_after.jpg)

From orbit the same shaders draw the atmosphere as a thin shell around the planet.

## Cloud shadows and light shafts

`src/cloudshadow.rs`, `shaders/cloud_shadow.wgsl`, `cloud_shadow_map_at` in `shaders/lighting.wgsl`.

The clouds' shadows drift over the land with them. Each frame a compute pass bakes a **cloud shadow map**: a square
of 24 x 24 km centred on the camera, laid on the plane across the local up, `cloud_shadow_resolution` texels on a
side (512 by default: 47 m a texel). For each texel it takes the point in the middle of the cloud layer above it and
marches the ray to the sun through that point from the base of the layer to its top (10 steps, no more than 12 km
of a low sun's long path), summing `cloud_shape`, the same density function the sky marches, so the shadows belong
to the clouds you see and move with them. It stores the sunlight that gets through: `0.08 + 0.92 exp(-0.0105 *
depth)` (a third of the sky's own extinction, since cloud scatters most light onwards; the floor is the forward-scattered light of thin cloud).

A point below the clouds finds its texel by following its own ray to the sun up to the middle of the layer, so one
map serves the valley floor, a tree top and a hill alike, and shadows fall where the sun puts them (long and
off to the side at a low sun). Who reads it:

- `lit()`: the sun term of every material (terrain, trees, plants, grass, entities, PBR models) is multiplied by it,
  next to the shadow cascades or ray-traced shadows. Sky light is left as it is: under a cloud the ground is lit by
  the blue sky, as in life.
- The water's sun glint, foam and lit depths.
- The volumetric mist: every step of its march multiplies the cascade shadow by the cloud shadow, so the mist is
  lit only where sunlight comes through the gaps between clouds, and its shafts (god rays) take the clouds' shape.

The map fades out towards its edge (from 80% of the way out), and the strength fades as the sky closes over: an
overcast sky already dims the sun everywhere (the engine's `overcast` factor), so the shadows would only count it
twice. With no atmosphere, cloud shadows off or a fully overcast sky nothing is baked and the shaders read 1. From
high above the clouds the older deck shadow (`cloud_shadow_deck`, the cloud deck seen from orbit) takes over between
4 and 12 km above the cloud tops.

Settings: `cloud_shadows` (on), `cloud_shadow_resolution` (low 256, medium and high 512, ultra and extreme 1024).
`get_state` reports `cloud_shadows`. Cost: one compute dispatch of res^2 threads with 10 density taps each (512: 2.6
million taps a frame); the scene shaders add one bilinear fetch per lit pixel.

Limits: the mist only reaches `shadow_distance` (it marches the shadow cascades), so the shafts through cloud gaps
are seen within that range, not as kilometre-long beams across a valley; the screen-space crepuscular rays
(`crep_rays`) still draw those towards a low sun. Beyond 12 km from the camera the clouds cast no shadow from the
ground's point of view. The map follows the camera without snapping to its texels: at 47 m a texel the soft edges
do not crawl visibly, but a cloud edge can shimmer slightly at 256.

## Volumetric mist and fog

The pass before the temporal resolve (`fs_vol` in postfx.wgsl) marches along each view ray at half resolution, in 24
steps that grow with distance. What it finds in the air:

- **Mist** (`mist`): a layer near the ground, thicker in the hollows below the camera and gathered in drifting patches.
  Each step tests the shadow map (and the [cloud shadow map](#cloud-shadows-and-light-shafts)), so lit mist scatters
  sunlight towards the camera and shafts appear between trees and under the canopy edge. `mist: 0` takes it out.
- **Fog banks**: in a thick fog (`fog_density` over 0.0012 per metre at the ground) banks and wisps of thicker fog drift
  through the even height fog. They are cut from the clouds' tiling noise, anchored to the world, flatter than they are wide.
  Banks, sky and far land share one light (`fog_glow` in common.wgsl), so a bank shows by what it hides, never as a patch.
- **Ground mist**: on still mornings (`wind` under about 1) with a low sun, in country that is not dry, mist a few metres
  deep pools at and below the level of the ground under the camera.
- **Dust**: a dry place (climate moisture under about 0.2) with `wind` over 1.4 hazes over in ochre.
- **Lamps**: at night, or by day in fog and rain, every lamp, fire and headlight lights the air it shines through: a
  halo round a lamp, a cone in front of a headlight or under a street lamp. The march reads the light clusters, so
  only the lamps that reach a piece of air count; the falloff with distance is integrated along each piece, so halos
  are smooth. Lamps with shadow maps cast shadows into the air (ray traced ones do not). In clear air this is skipped.

`fs_vol_apply` brings the half-size result up to full size, weighing its samples by depth so a halo behind a wall's edge
does not run over the wall.

- **Height fog** (`fog_density`, `fog_falloff`): an analytic exponential fog applied in the scene shaders, tinted
  by the sky lookup. It gives distant ridges their separation. The march does not count it again; it only dims its
  lamps by it. A thick fog lies low (`fog_of` in engine.rs): some 150 m deep above the ground under the camera, so hills and
  towers stand out of it, the sun is a pale disc, and the sun's beam on the ground fades with its shadows. The `fog`
  preset has a half-clear sky above it.

## Lightning

`Engine::strike` says which strike's flash is seen at a moment: its brightness, compass direction, distance (350 m to 9 km),
shape number and age, and whether it stays inside the cloud. The sky draws it (`lightning_sky` in sky.wgsl): the cloud is lit
from inside round the place, thick billows dark in front of it, and a stroke to the ground shows its channel, standing in
the world at its distance: a kinked trunk with branches that thin out, dim and fork, white near by, orange through far rain.
The restrikes run down the trunk alone, as real ones do. The thunder comes from the same strike, so it is as late as the
channel is far. `lightning: 2` holds one stroke on for a picture; another `time_of_day` shows another shape.

## Rain and snow

`src/precip.rs`, `shaders/precip.wgsl`. Falling rain and snow are things in the world, not a layer over the picture. The
GPU makes every drop and flake from its number; the CPU only says how many to draw and keeps the running sums (how far
things have fallen, where the wind has carried them), so a change of wind or rain moves nothing by a jump. In dry weather
nothing is drawn.

- **Boxes.** Drops fill boxes of 10, 30 and 90 m that wrap round the camera, flakes boxes of 8, 16, 30 and 60 m, so each
  keeps its place in the world while you move through it. What stands in front of them hides them (the scene's depth). At most 44,000
  drops and 100,000 flakes, fewer the lighter it falls.
- **Rain.** Drops of 1 to 3.4 mm fall at 6 to 9 m/s and lean with the wind and its gusts. A streak is as long as the drop
  moves past the eye while a shutter of 1/60 s is open, so from a moving car they come at the windscreen. A
  streak is never thinner than a pixel; it gets fainter instead. A drop shows what it bends into the eye, mostly sky:
  pale against dark trees, hardly seen against bright cloud, and a glint when a lamp or the sun is behind it.
- **Snow.** Flakes of 4 to 18 mm fall at 0.8 to 1.6 m/s, each on its own eddies, out of focus close to the eye, lit by the
  sky, the sun and lamps. Hard snow in a strong wind (preset `blizzard`) hides the end of the street.
- **Splashes.** Within 10 m, drops land in cells of the ground that stay put. Where a cell's surface lies is read from last
  frame's depth, so the ground, a roof and the bonnet of a car all splash; walls and grass do not.
- **Far curtains.** Beyond the boxes, three tubes at 40, 80 and 160 m carry fine threads and sheets that drift with the
  gusts.
- **Shelter.** Nothing is drawn in the roofed space round the camera (`src/shelter.rs`), under water, in space or above
  the clouds, and less falls under dense trees (the [sky occlusion map](#sky-occlusion-map)).
- **With TAA.** A streak is somewhere else every frame, and the temporal resolve would average it away. What covers a
  pixel is taken off the picture's alpha, and there `fs_taa` trusts the new frame over the history.

## Temporal anti-aliasing

`taa` (on by default). The camera is shifted by less than a pixel in a different direction each frame and the
frames are blended with a reprojected history, clamped to the colours of the current neighbourhood to avoid
ghosting. Besides smoothing edges, TAA is what integrates the dithered effects into clean results: soft shadow
taps, the cross-fade between tree levels of detail and the leaf alpha edges.

The history itself has no jitter in it: it is looked up where the pixel's centre was, not where this frame's sample
lies. Where a point was follows from its depth and the two cameras. What moves by itself (people, cars, doors, anything
a script moves) says where it was: `src/movers.rs` draws the nearest 512 of them once more into a motion texture, with
this frame's place and the last one's. Limbs and wheels follow the body they belong to.

### Measuring a steady picture

A still can look perfect while the same view crawls and flickers as soon as the camera moves.
`autbot steady --views "x,z,height,yaw,pitch;..."` puts numbers on it. With the world's clock standing still it plays
three moves from each view (`still`, a `walk` and a `turn`), and compares every frame with what the same camera sees
when it waits for the picture to settle, drawn at twice the resolution:

- `shimmer`: how much pixels change from frame to frame beyond what the move itself changes, on average and for the
  worst hundredth: crawling edges, sparkling highlights, boiling noise;
- `error`: the mean difference from the settled picture;
- `sharpness`: the strength of fine detail as a share of the settled picture's (below 1 is blurred, above it jagged or
  over-sharpened).

The first two are in steps of 8-bit brightness. Compare two builds or settings on the same views; `--out` saves the
last frame and the settled one, and `AUTBOT_SHADER_DIR` tries a shader without a build.

`msaa` (1 or 4 samples, restart needed) is available in addition. `sharpen` restores the crispness TAA takes away.
`render_scale` renders the scene at a fraction (or multiple) of the window's resolution; see the next section.

## Upscaling: render scale, TAAU and DLSS

`render_scale` (1) renders the scene at a fraction of the window's resolution: 0.5 draws a quarter of the pixels.
Names work too: `native` 1, `ultra_quality` 0.77, `quality` 0.67, `balanced` 0.58, `performance` 0.5,
`ultra_performance` 0.33 (`set_settings {"render_scale": "balanced"}`). Above 1 it supersamples. Text, HUD and
menus are always drawn at the window's resolution. `upscaler` chooses how the picture gets back up:

- **`taau`** (default): temporal upscaling inside the TAA pass. The history is kept at the window's resolution.
  Each output pixel takes the frame's samples nearest its centre, weighted by distance (a Gaussian fit of
  Blackman-Harris, in output pixels); the jitter cycles through more positions the lower the scale (8 per output
  pixel an input pixel covers, `jitter_phases`: 16 at 1, 32 at 0.5, 64 at 0.33 and below), so every output pixel
  is hit squarely now and then, and a sample that lands squarely counts for more in the blend. The history is
  reprojected with motion from the depth and last frame's camera, sampled Catmull-Rom, and clipped to the
  neighbourhood's colour spread. Bloom, exposure, tone mapping and grading then run at the window's resolution.
- **`off`**: TAA at the internal resolution, then the final pass stretches the picture (bilinear). This is how
  `render_scale` worked before.
- **`dlss`**: NVIDIA DLSS Super Resolution ([below](#dlss)). Where it is not built in or not supported it falls
  back to `taau`; `get_state` shows `upscaling.upscaler` (what is in effect), `upscaling.render_resolution` and
  `upscaling.dlss` (why not, if not).

Limits: swaying leaves, swinging limbs and turning wheels have no motion of their own and rely on the colour clipping
(faint trails behind fast thin things at low scales). Texture
LOD is not biased for the lower resolution (wgpu samplers have no mip bias), so textures are a little softer
than a native frame's at low scales. The AO, bounce light and shadow denoiser work at the internal resolution.

### DLSS

DLSS comes through the [`dlss_wgpu`](https://github.com/bevyengine/dlss_wgpu) crate, the one Bevy uses. Its release
6.0.1 targets wgpu 30 (this engine's) and DLSS SDK 310.9.1. It works only with wgpu's **Vulkan** backend (no
DirectX 12 path), so with the feature built in the engine makes a Vulkan instance through `dlss_wgpu` (unless
`WGPU_BACKEND` names another backend or `AUTBOT_DLSS=0`). It is a cargo feature, `dlss`, off by default, because
building it needs NVIDIA's SDK.

Building on Windows (Ben's RTX 4090):

1. Read and accept the [DLSS SDK licence](https://github.com/NVIDIA/DLSS/blob/v310.9.1/LICENSE.txt), then
   `git clone --branch v310.9.1 https://github.com/NVIDIA/DLSS C:\sdk\DLSS`.
2. Install the [Vulkan SDK](https://vulkan.lunarg.com/sdk/home) (its installer sets `VULKAN_SDK`) and LLVM/clang
   (`winget install LLVM.LLVM`; bindgen needs `libclang`, set `LIBCLANG_PATH=C:\Program Files\LLVM\bin` if it
   is not found).
3. In PowerShell: `$env:DLSS_SDK = "C:\sdk\DLSS"` (an absolute path), then
   `cargo build --release --features dlss`.
4. Copy `C:\sdk\DLSS\lib\Windows_x86_64\rel\nvngx_dlss.dll` next to `autbot.exe` (and, when shipping, the
   licence text from section 9.5 of the SDK's `doc/DLSS_Programming_Guide_Release.pdf`).
5. Run with `--set upscaler=dlss --set render_scale=quality` (or from the console: `set upscaler dlss`).
   The log says `DLSS Super Resolution: available`; `get_state` shows `upscaling.upscaler: "dlss"`.

On Linux the same with `export DLSS_SDK=...` and `libnvidia-ngx-dlss.so.310.9.1` beside the executable.

What is wired: the HDR scene colour before tone mapping (with DLSS's own auto exposure), the reverse-Z depth,
motion vectors at the render resolution (`fs_motion` in `postfx.wgsl` for the camera, `movers.rs` over it: unjittered, current minus previous,
in uv; scaled by minus the render size, as Bevy does), the jitter in render pixels (+y down) and a reset after
camera cuts. The quality mode follows `render_scale`: 0.9 and above DLAA, 0.62 Quality, 0.54 Balanced, 0.42
Performance, below that Ultra Performance; the render resolution is the one DLSS asks for. DLSS writes the TAA
history target at the window's size and bloom, exposure and tone mapping follow as usual. If DLSS fails at run
time the engine logs it and falls back to `taau`.

**Not verified on hardware.** The integration was built and type-checked against `dlss_wgpu` 6.0.1's API, but
the cloud machines have no NVIDIA GPU and the SDK cannot be fetched there, so it has not been run. The jitter
and motion-vector signs follow Bevy's working integration; if the picture smears or shimmers with DLSS, those
signs are the first thing to check (`dlss::jitter_pixels`, `fs_motion`).

**DLSS Ray Reconstruction** is in `dlss_wgpu` (`DlssRayReconstruction`) but not wired: it replaces the
denoisers and the upscaler together and needs a G-buffer the forward renderer does not make (diffuse albedo,
specular albedo, normals, roughness, and the colour of the noisy ray-traced lighting before any denoising). Every
material shader would have to write those as extra render targets in the main pass. Until then the
[shadow denoiser](#shadow-denoiser) does that job for the sun's shadows.

**Frame generation** (DLSS 3/4 Frame Generation) is not available to wgpu: NVIDIA ships it through Streamline
with Reflex, which hooks the swap chain (DirectX 12, and Vulkan only through Streamline's own layer), and
`dlss_wgpu` does not wrap it. It would need Streamline bindings and control of the present path that wgpu does
not expose. Not done.

## Bloom, exposure and tone mapping

1. **Bloom** (`bloom`): the image is downsampled through 6 levels and added back, giving a soft glow around very
   bright areas (the sun through leaves, emissive entities).
2. **Automatic exposure** (`exposure_speed`, `exposure`): the average brightness of the image is measured and the
   exposure adapts over time, like an eye or a camera: walking from a meadow into dense forest brightens the
   image after a moment. `exposure` multiplies the result.
   A scene brighter than ordinary ground can be (snow, white cloud) keeps part of that, so snow is white and not the
   middle grey a light meter would make of it.
   On top of that each part of the picture gets some exposure of its own, from the wide blur of the bloom
   (`LOCAL_EXPOSURE` in `postfx.wgsl`): land under a bright sky opens up, as it does for the eye. By day, a picture that is
   mostly in shade (`shady`) holds its sunlit parts and the haze low over the horizon back further.
   The white balance follows the sun part of the way, as a camera's does: a low sun paints warm what it reaches and the
   shade beside it stays cooler.
3. **Tone mapping** (`tonemap`): `agx` (default) is a filmic curve that keeps colours from clipping to pure
   white or over-saturating in bright light; `aces` has more contrast.
4. **Grading:** `contrast` (above 1 it is a smooth S-curve, so shadows deepen and highlights roll off without clipping), `saturation`, `white_balance`, `vignette`, then `sharpen` and a dither against banding. In the photoreal style muted colours gain a little more than vivid ones and shadows lean cool while highlights lean warm. AgX alone ends a white wall in the sun at three quarters of white: the photoreal grade opens the top up again, steepens the middle and gives muted colours back some strength (`punch` in `fs_final`; a quarter of it at night). In the shade that curve bites less and changes brightness only, and red to yellow (skin, rock, sand, dry grass) is held back.
5. HUD, menu and console text.
6. On an HDR display, the curve continues above paper white to the display's peak ([HDR output](#hdr-output)).

## HDR output

`src/hdr.rs`, `shaders/hdr.wgsl`, the end of `fs_final` in `shaders/postfx.wgsl`, `fs` in `shaders/text.wgsl`.

On an HDR display the window is presented in HDR. wgpu 30 reports, for each surface format, the colour spaces the
surface can present it in (`SurfaceCapabilities::format_capabilities`), and the state of the display
(`Surface::display_hdr_info`; on Windows from DXGI, for DirectX 12 and Vulkan alike: whether the output is in HDR
mode, its peak and its SDR white level). The engine uses, in order:

1. **scRGB**: `Rgba16Float` with `ExtendedSrgbLinear` (Vulkan `VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT`, DXGI
   `G10_NONE_P709`): linear BT.709, 1.0 = 80 nits. What the Windows compositor works in.
2. **HDR10**: `Rgb10a2Unorm` with `Bt2100Pq` (Vulkan `HDR10_ST2084_EXT`, DXGI `G2084_NONE_P2020`): BT.2020
   primaries, PQ-encoded absolute nits.

`hdr_output` `auto` (default) uses one when the surface offers it and the display does not say it is in SDR mode
(DirectX 12 offers both colour spaces whether Windows HDR is on or not, so the display's word decides; on Vulkan
outside Windows the display says nothing and the drivers list HDR colour spaces only for HDR outputs). `on` uses
one whenever the surface offers it, `off` never. The display is asked again every two seconds, so switching Windows
HDR on or off while playing is followed. The console says when HDR output turns on or off; `get_state` reports
`display` (`hdr`: scrgb, hdr10 or off; what the surface offers; what the display reports; the peak and paper white
in use).

**The curve.** The final pass makes the SDR picture exactly as before (exposure, AgX or ACES, grading, display
encoding), then for an HDR window (`hdr_from_display`):

- decodes it to light relative to paper white (gamma 2.2, the engine's own display encoding)
- leaves everything below a knee of 0.6 of paper white alone, so shadows, mid-tones and colours look as in SDR,
  only at the paper-white brightness the player chose
- above the knee continues the curve with a rational segment, slope 1 at the knee, rising monotonically to the
  peak (`hdr_peak_nits / hdr_paper_white`, 5 by default) at the top of the SDR range: what AgX squeezed into its
  last few percent (the sun, its glints on water and metal, sunlit cloud, bright sky near the sun) gets the
  display's headroom. It acts on luminance, so hues are kept; saturated colours below the knee's luminance stay
  at most at paper white.
- encodes: scRGB = nits / 80; HDR10 = BT.709 to BT.2020 (BT.2087 matrix), then the ST 2084 PQ curve.

Menus, HUD and console text (`text.wgsl`) are drawn at paper white: their sRGB colours are decoded and encoded the
same way without the highlight segment. The bloom, exposure and grading are untouched; the SDR path is the same code
with the HDR step skipped (`Globals::hdr.x` = 0).

Settings: `hdr_output` (auto), `hdr_peak_nits` (1000; 0 = the peak the display reports), `hdr_paper_white` (200;
0 = Windows' SDR content brightness slider).

**What stays SDR.** Screenshots, `shot`, `capture_build` and every other off-screen render are always SDR in the
renderer's own format, so pictures look the same on any display. The splash and Autbot Studio (whose painter draws
SDR) switch the window back to SDR while they are up.

**What is verified, and what is not.** The cloud machines have no display and lavapipe no HDR surface, so the HDR
window itself has not been seen. Verified: the shader's curve and encoders, run on the GPU into an `Rgba16Float`
target and read back (`hdr::tests::hdr_curve_on_the_gpu`): black stays 0, below the knee the output is the SDR
level times paper white, the ramp rises monotonically to exactly the peak (1000 nits) at white, PQ codes match the
ST 2084 reference points (100 nits 0.508, 1000 nits 0.752), the HUD sits at paper white and hues are kept; the
choice of format and colour space against surface capabilities (`hdr::tests`); and that SDR output is unchanged:
the SDR path runs the same code with the HDR step skipped, and a `shot` with `cloud_shadows` off differed from
main's in 113 of 518,400 pixels by 1/255, less than two runs of main differ from each other on lavapipe. On Ben's RTX 4090 (Windows, Vulkan by default; NVIDIA's driver lists both scRGB and HDR10 when
Windows HDR is on) the first things to check are that `get_state` shows `display.hdr: "scrgb"` with Windows HDR on,
that the picture's mid-tones match SDR at about the system's SDR brightness, and that highlights are brighter. wgpu
does not set HDR metadata (MaxCLL, mastering luminance), so the display or Windows tone maps anything above its own
peak.

## Terrain, water, vegetation, grass, entities

- **Terrain** (`shaders/terrain.wgsl`): cube-sphere quadtree patches, displaced by the body's terrain recipe in
  the vertex shader. The fragment shader chooses ground materials from height, slope, forest density and
  moisture and blends 16 ground textures. Beyond `tree_distance` it paints the forest canopy, so the
  planet looks forested from any distance.
  **Photographed surfaces.** 15 of the 16 are photo scans under CC0 (`assets/scans/ground`, sources in
  `assets/scans/SOURCES.json`): leaf litter, soil, moss, turf, scree, granite, sand, limestone, sandstone, basalt,
  shingle, desert floor, dry mud, snow and wind ripples; the needle carpet is generated. `GROUND_LAYERS` in
  `src/groundtex.rs` gives each its real size, its depth and its mean colour (the shader holds the same tables, and a
  test compares them). Each scan is recoloured to that mean, so the biomes' and rocks' own tints decide the colour and
  the scan brings the detail. They are 2048 pixel BC7 arrays with mip levels (1024 without BC support), made once and
  kept in the cache beside the executable.
  **No repeating tiles.** `ground_read` draws a layer twice, shifted, and changes from one to the other along the
  contours of a slow noise, seams following the heights. Rock looks alike at every size, so it is drawn at up to four
  (the scan's own, 15, 61 and 306 m), each while it is large enough on the screen; granite and basalt take the joints
  of the bedded limestone, turned upright, for the three larger ones. Loose ground is drawn at its real size near the
  camera and keeps only a drift of colour further out.
  **Snow** lies where the rock's relief lets it: on ledges and in hollows, not as an even coat.
  **High ground.** The mesh leaves out detail too small to see at a distance. That distance counts from the ground
  under the camera, not from the datum (`datum_dist`), so a summit 2 km up keeps its ribs and clefts.
  **Relief.** Up close the ground has real depth, by the same rule as bark: each ground layer has a height map
  (the alpha of its first texture), a normal map, and a depth in metres. Within about 8 m the view ray is traced into
  the layer that covers the spot (on rock once for each projection it is laid from), a short second trace towards
  the sun gives the layer's own shadow (`Surface.sun_occ`), and cavities are darkened by their depth; it fades
  out by 15 m. The top of the relief is the mesh surface, so plants, stones and litter still stand on the ground.
  Boulders and outcrop blocks are vegetation meshes (`shaders/veg.wgsl`); they carry the same rock scans.
- **Water** (`shaders/water.wgsl`): the sea-level sphere, drawn with the terrain's patches wherever the ground
  dips below it. Depth sets colour and opacity. Small waves come from a looping tile of a real wind-sea spectrum
  (`src/waves.rs`: 24 m, 128 x 128 texels, 48 moments of a 12 s loop), laid over the swell at several sizes. Waves
  too small to see at a distance are not lost: their steepness widens the sun's glitter path and softens the mirror,
  as on a real sea. It reflects the sky with its clouds and the scene on screen, and light shines green through the crests. Rivers have their
  own ripples along the flow.
- **Vegetation** (`shaders/veg.wgsl`): see [VEGETATION.md](VEGETATION.md).
- **Grass** (`shaders/grass.wgsl`): nothing comes from the CPU. Compute passes work out the tufts of two lattices as
  their cells come into range (blades every 0.42 m, the far sward every 1.68 m) and list those in view by level each
  frame; four indirect draws follow (near blades, under-layer cards, far sward, blades with one bend). See
  [VEGETATION.md](VEGETATION.md#grass-and-the-far-canopy).
- **Entities** (`shaders/entity.wgsl`): primitives, `tree:` meshes and glTF models with a colour and an emissive
  strength, lit by the same `lit()`. Instances that share a mesh are drawn in one instanced call. Which instances
  are drawn is chosen by projected size, not distance (`src/ent_draw.rs`): those under `entity_min_pixels` across
  are left out, those just above it dissolve with a moving screen-space dither (`fs_fade`, a pipeline of its own so
  the solid ones keep early depth testing), and past `entity_budget` the largest are kept. The instance buffer
  grows by doubling (up to 1,048,576). Shadow casters must cover `shadow_min_texels` in their cascade and be
  `entity_shadow_pixels` across on screen. All entity meshes live in one sub-allocated arena; adding one writes
  only that mesh, and a full arena doubles with a GPU copy. See [PERFORMANCE.md](PERFORMANCE.md#entities-at-city-scale).
  With `meshlets` on (off by default: on an RTX 4090 at street level it cost about 0.5 ms a frame more than it saved) the instances that pass this selection are not drawn mesh by mesh but culled
  cluster by cluster on the GPU: see the next section.

## Entity clusters (meshlets)

Buildings, props, vehicles and imported models are drawn through GPU cluster culling (`src/meshlets.rs`,
`shaders/meshlet_cull.wgsl`). Vegetation keeps its own GPU path and the terrain its quadtree.

- **Clusters.** When a mesh enters the entity arena it is also cut into clusters of at most 64 vertices and 124
  triangles with meshoptimizer, each with a bounding sphere and a normal cone (the directions its triangles face).
  They live in one more growable buffer next to the arena; the arena's own index buffer is untouched, so the
  instanced path and the ray tracing BLASes read it as before.
- **Each frame** the instances the CPU kept (selection by projected size, dissolve band, the per-cascade shadow
  tests) go to the GPU as one record per instance and list. There are five lists: camera solid, camera dissolving
  and shadow cascades 0 to 2. A compute pass runs one thread per cluster and drops those outside the list's
  frustum; for the camera lists also those whose triangles all face away (normal cone), those behind last frame's
  depth pyramid (Hi-Z, with `occlusion_culling`) and those whose screen box holds no pixel centre. A second pass
  writes the survivors' triangles into one index buffer, and each list is one `draw_indexed_indirect`: the vertex
  shader `vs_cluster` (`shaders/entity.wgsl`) reads the vertex from storage and shades it with the same code as the
  instanced path, so the picture is the same.
- **What stays instanced:** the glass pass, the farthest shadow cascade (3), skinned and soft-body meshes (their
  vertices move, so they leave the cluster path the first time their vertices are written), and any list whose
  index buffer would not fit in the GPU's largest storage binding that frame. If the vertex arena is larger than
  four storage bindings, or the setting is off, everything is instanced as before.
- **Hi-Z.** The depth pyramid is now built straight after the main pass, before the glass pass: glass writes depth
  but hides nothing behind it. The cluster test takes the screen box of the sphere's eight cube corners and picks
  the pyramid level from the base size (on lavapipe `textureDimensions(t, level)` with a computed level returned the
  size of the level above, which left holes in facades).
- **Shadows** gain the most: a cascade's frustum is long and thin, and most clusters of a city fall outside it.
- **Mesh shaders** would skip the index buffer. wgpu 30 has them only as an experimental feature, with naga output
  on Vulkan only and known failures on llvmpipe, so the path uses compute plus an ordinary vertex shader that runs
  on every GPU the engine supports; a mesh-shader variant is future work.
- `profile` and `get_stats` report `render.entities.meshlets`: lists on, records, clusters tested and visible,
  triangles offered and drawn per list (drawn is read back a few frames late), and buffer sizes.

Measured on lavapipe (CPU Vulkan, 960 x 540, `--preset low`) in a `plan_city` downtown of 896 buildings (3,229
entities), street view, meshlets off / on:

| | off | on |
| --- | --- | --- |
| frame (avg of 12, two runs) | 1,300 / 1,294 ms | 1,245 / 1,249 ms |
| entity draw calls (camera / shadows) | 226 / 90 | 2 / 2 |
| camera triangles | 1,857,372 | 1,122,349 |
| shadow cascade 0 triangles | 956,912 | 26,420 |
| GPU shadow cascade 0 / 1 / 2 | 28.5 / 36.5 / 66.3 ms | 12.7 / 28.4 / 61.4 ms |
| GPU entities (main pass) | 246 ms | 260 ms |
| GPU cluster cull | | about 10 ms |

From the air (the city small on screen) both take 753 to 762 ms. Screenshots with the path on and off differ no
more than two shots with it off (no pixel by more than 32 of 255). Lavapipe runs the compute passes on the same CPU
cores as everything else, so gains on a real GPU are not measured yet.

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
| Local lights | `max_lights`, `clustered_lights` |
| Atmosphere | `mist`, `fog_density`, `fog_falloff`, `time_of_day`, `time_scale`, `cloud_shadows`, `cloud_shadow_resolution` |
| Anti-aliasing and upscaling | `taa`, `msaa`, `sharpen`, `render_scale`, `upscaler` |
| Ray tracing | `raytracing`, `rt_distance`, `sun_angle`, `rt_denoise`, `gi`, `gi_probes`, `gi_bounce`, `rt_reflections`, `rt_reflection_roughness`, `rt_reflection_distance`, `rt_reflection_plants` |
| Wet weather | `rain`, `wetness`, `puddles` |
| Glass | `glass_refraction` |
| Buildings and props | `meshlets`, `occlusion_culling`, `entity_budget`, `entity_min_pixels` |
| Characters and props | `skin_sss`, `hair_shading`, `material_layers` |
| Anti-aliasing | `taa`, `msaa`, `sharpen`, `render_scale` |
| Image | `bloom`, `exposure`, `exposure_speed`, `tonemap`, `contrast`, `saturation`, `white_balance`, `vignette`, `fov` |
| HDR display | `hdr_output`, `hdr_peak_nits`, `hdr_paper_white` |

Ranges and defaults: [SETTINGS.md](SETTINGS.md).

## Limits

- Local lights cast shadows only from the brightest few at a pixel (rays) or the nearest few lights (maps, no plant shadows). At most 4096 shade a frame (`max_lights`). Emissive entities glow and bloom but do not light their surroundings unless they carry a light.
- Without ray tracing, indirect light is screen-space: what is off screen does not bounce light, and the effect lags one frame. With it, traced light probes carry two bounces ([Global illumination](#global-illumination)).
- Without ray tracing (or with `rt_reflections` off) water and puddles reflect only what is on screen and other glossy surfaces only the sky. With it, reflections are one ray a pixel averaged by TAA, with no denoiser of their own, and what they hit off screen is shaded plainly ([Ray-traced reflections](#ray-traced-reflections)). Glass is a single layer.
- Clouds cast shadows within 12 km of the camera only; the mist's shafts through them reach `shadow_distance`.
- HDR output has not been seen on a real HDR display yet ([HDR output](#hdr-output)); screenshots are SDR.
- TAA can leave faint trails behind thin fast-moving geometry: there are no per-object motion vectors.
- Entity cluster culling (`meshlets`) is off by default: on an RTX 4090 it was about 0.5 ms slower than the instanced
  path at street level ([Entity clusters](#entity-clusters-meshlets)).
- Ray-traced shadows are denoised one frame late (see [Shadow denoiser](#shadow-denoiser)).
- The ground and plants keep their procedural textures; only models and vehicles use texture files.
- On Selene, which has no atmosphere, the sky on the night side may still show a faint grey gradient. This is a
  suspected engine fault, listed in [TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).
