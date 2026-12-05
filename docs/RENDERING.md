# Rendering

What the renderer draws each frame and how. Read [ARCHITECTURE.md](ARCHITECTURE.md) first for the overall
structure. Source: `src/renderer.rs` and `shaders/*.wgsl`.

<!-- UPDATE-AFTER-MERGE: the lighting branch rewrites most of this page (GI, PBR materials,
     atmosphere, volumetric fog, TAA), the vegetation branch replaces the tree meshes and leaf
     shading, and the perf branch adds a depth pyramid / Hi-Z pass, render scale and presets.
     Re-derive the pass list from Renderer::render and re-check every number. Replace the
     "Limitations" list with what is still true. -->

## Platform layer

- **API:** [wgpu](https://wgpu.rs) 30. On Windows it runs on Vulkan or DirectX 12 and chooses one itself (Vulkan on the development machine).
  Set the environment variable `WGPU_BACKEND` to `dx12` or `vulkan` to force one.
- **Adapter:** the high-performance GPU is requested (the discrete card on a laptop).
- **Required GPU feature:** `INDIRECT_FIRST_INSTANCE`. Without it the engine exits with a message, because
  GPU-driven drawing depends on it. `DEPTH_CLIP_CONTROL` is used when available so shadow casters behind the
  light's near plane are not clipped.
- **Shaders:** WGSL, embedded in the executable at build time. `shaders/common.wgsl` (uniforms, world functions,
  lighting helpers) is prepended to every other shader except `post.wgsl` and `text.wgsl`.

## Render targets

| Target | Format | Notes |
| --- | --- | --- |
| Scene colour | `Rgba16Float` (HDR) | Multisampled 4x when `msaa` is 4, resolved to a single-sample texture. |
| Scene depth | `Depth32Float` | Reverse-Z: cleared to 0, the near plane is 1. Infinite far plane, near plane 0.1 m. |
| Shadow maps | `Depth32Float` array, 4 layers | `shadow_resolution` squared each. |
| Sky lookup | `Rgba16Float`, 256 x 128 | Written by a compute shader every frame. |
| Output | the window's sRGB surface, or `Rgba8UnormSrgb` for screenshots | |

## Frame passes

All passes are recorded into one command buffer per frame (`Renderer::render`).

| # | Pass | Type | What it does |
| --- | --- | --- | --- |
| 1 | Sky bake | compute | Integrates atmospheric scattering for 256 x 128 directions into the sky lookup texture. |
| 2 | Cull | compute | One thread per instance slot entry: distance cull, LOD choice, frustum test against 5 views, append to visible lists. |
| 3 | Finalize | compute | Clamps the indirect draw counts to list capacity. |
| 4 | Grass prep | compute | One thread per grass grid cell: decides whether a tuft grows there and stores its position, normal and amount. |
| 5-8 | Shadow cascades 0 to 3 | depth only | Terrain nodes, vegetation (indirect), and entities (first three cascades only). |
| 9 | Main | HDR colour + depth | In this order: vegetation, entities, terrain, grass, sky, water. |
| 10 | Post | to output | Exposure, glow, tone mapping, saturation, vignette, dither; then HUD and console text. |

Vegetation is drawn first in the main pass because trunks and crowns near the camera hide much of the terrain,
which saves fragment work on the more expensive terrain shader. The sky is drawn after all opaque geometry and
only fills pixels nothing else covered. Water is last because it is blended.

With no entities, a frame is 107 draw calls: 27 in the main pass and 20 in each shadow pass on average.
Each entity adds four (one in the main pass, three in shadow passes).

## Terrain shading

`shaders/terrain.wgsl`

- **Geometry:** see [ARCHITECTURE.md](ARCHITECTURE.md#terrain). Normals come from differences of the
  height function, plus a noise-based detail normal within 250 m.
- **Material:** chosen per pixel from height, slope and noise, with no textures. Grass in two tones, a darker
  forest floor where forest density is high, dirt and then rock as the slope increases, sand within 1.5 m above
  the water line, snow above about 1250 to 1450 m on gentle slopes.
- **Under-forest shade:** beyond the shadow distance, where no tree shadows exist, the ground under forest is
  darkened by up to 60 % so distant forest floors do not glow.

### Far canopy

Past about 80 % of `tree_distance`, individual trees fade out and the terrain takes over:

1. The vertex shader lifts the surface by 15 to 20 m (more for conifers) times the forest density, scaled by `canopy_height`.
2. The fragment shader lays a cellular noise pattern with 5.5 m cells over it. Each cell is one crown: it gets its
   own leaf colour, a dome-shaped normal and darker edges. At very long range, where a crown is smaller than a
   pixel, the pattern is replaced by its average.
3. Lighting on canopy pixels uses the same wrap lighting as real foliage.

The result is a continuous forest to the horizon for the cost of the terrain alone. The hand-over between real
trees and the canopy layer is visible as a change in texture if you look for it, mostly from the air.

## Vegetation shading

`shaders/veg.wgsl`, meshes from `src/treegen.rs`

- **Instancing:** the vertex shader fetches its instance through the visible list, rotates around Y, scales, and
  adds wind. Each instance gets a small random tint so neighbouring trees differ.
- **Wind:** a slow gust, two sway frequencies and a fast flutter, weighted per vertex (zero at the trunk base,
  strongest at leaf tips) and multiplied by the `wind` setting.
- **Leaves without textures:** leaf cards carry only UVs and a material id. The fragment shader computes the
  shape procedurally: a cluster of six leaves for broadleaf cards, a twig with needles for conifers, leaflets for
  ferns. With MSAA on, the alpha edge is sharpened and written as alpha-to-coverage, which gives smooth leaf
  edges without sorting.
- **Bark and rock:** procedural colour variation; rocks get moss on upward-facing surfaces.
- **Foliage lighting:** wrap diffuse (`0.6 x N.L + 0.4`), a translucency term when looking towards the sun through
  leaves, shadows softened to 30 % minimum ("light leaks through foliage"), and ambient occlusion baked per vertex
  from how deep a leaf sits in the crown. Trunks and ferns receive less sky light low down and a green tint, to
  suggest light bounced off leaves.
- **Voxel crowns (LOD2):** real geometry, shaded as foliage with flat cube faces. This is why mid-distance trees
  look blocky.

## Grass

`shaders/grass.wgsl`

Grass has no stored data at all. A grid of cells 0.42 m apart, centred on the camera and `grass_distance` in
radius, is evaluated by a compute pass each frame. For each cell it hashes a jittered position, thins the grid
with distance, and asks the world functions whether grass grows there (less under forest, none on steep slopes,
under water or above 1300 m). The draw call then renders one tuft of three blades (27 vertices) per cell; empty
cells collapse to nothing. Blades bend with the wind and take the terrain's normal for lighting.

## Sky, sun and clouds

`shaders/sky.wgsl`, `Engine::sun`

- **Sun direction:** the sun moves on a tilted circle: `time_of_day` 6 is sunrise, 12 the highest point, 18
  sunset. There is no latitude, season or date.
- **Sun colour:** white light attenuated by Rayleigh and Mie extinction for the current air mass (Kasten-Young
  formula), so it turns orange and red near the horizon. Intensity fades to zero just below the horizon.
- **Night:** when the sun is down, the light source becomes a moon opposite the sun with a bluish colour at 4 % of
  the sun's intensity. Exposure is raised by up to 6x at night, which keeps the world visible but makes night look
  like a pale overcast day rather than darkness.
- **Sky lookup:** single scattering with Rayleigh and Mie terms, 16 view samples and 4 light samples per
  direction, on a planet of radius 6360 km with a 60 km atmosphere. The upper hemisphere gets 98 % of the texture.
- **Sky dome:** a full-screen triangle that samples the lookup, adds the sun disk, stars at night (hashed points),
  and one layer of clouds.
- **Clouds:** a flat layer at 2200 m made from fractal noise, drifting with time, with a cheap self-shadow term
  (a second noise sample towards the sun). They are painted on the sky only: they cast no shadows on the ground
  and you cannot fly through them.

## Ambient light and fog

`shaders/common.wgsl`

- **Ambient:** three samples of the sky lookup (zenith, horizon towards the sun, horizon away from it) blended by
  the surface normal, plus a dim ground bounce for downward-facing normals.
- **Fog:** exponential height fog integrated analytically along the view ray (`fog_density`, `fog_falloff`), tinted
  with the horizon colour and brightened towards the sun.
- **Aerial perspective:** a separate wavelength-dependent term that shifts distant terrain towards the horizon
  colour, strongest in blue. It is what makes mountain ranges separate into layers.

## Shadows

`renderer::cascade_matrices`, `shadow_factor` in `shaders/common.wgsl`

- Four cascades split the view range at 3.5 %, 11 %, 32 % and 100 % of `shadow_distance` (24 m, 77 m, 224 m, 700 m
  on the high preset).
- Each cascade is a sphere around its slice of the view frustum, so its size does not change when the camera
  turns, and its origin is snapped to whole shadow texels. Both remove shimmering.
- Sampling is a 3 x 3 percentage-closer filter. Shadows fade out over the last 15 % of the shadow distance.
- Full-detail trees (LOD0) cast shadows only into the first cascade; further cascades use LOD1 and lower.

## Water

`shaders/water.wgsl`

One polar grid of 64 rings by 32 segments, centred on the camera at `water_level` and reaching 60 km. The
fragment shader evaluates the terrain height under each pixel: where the ground is above the water the pixel is
discarded, otherwise the depth sets the opacity (shallow water is clear). The surface normal is three layers of
animated noise. Shading is Fresnel reflection of the sky lookup, a sharp sun glint, and a dark body colour.
There is no reflection of terrain or trees, no refraction, and no shoreline foam. Water is a visual surface
only: it does not flow, and the player simply floats at its level.

## Entities

`shaders/entity.wgsl`

Primitives and glTF meshes share one vertex format with the vegetation (position, normal, colour, UV, flags).
Shading is diffuse sun light with shadows, sky ambient, a fixed-size specular highlight and `colour x emissive`
added on top. Each entity is one draw call. There are no textures and no per-entity materials beyond colour and emissive.

## Post-processing

`shaders/post.wgsl`

1. Multiply by exposure: the `exposure` setting, times up to 6 at night, times the eye-adaptation factor (1 in
   the open, up to 2.3 under dense canopy near the ground, changing over about a second).
2. Add a small glow from pixels brighter than 1, sampled in a cross shape (this is the star-shaped halo around
   emissive objects).
3. ACES filmic tone mapping.
4. Saturation, a slight vignette, and a one-level dither against banding.
5. Draw HUD and console text as instanced quads from an 8 x 8 bitmap font.

## Screenshots

`Renderer::render_to_image` renders the same frame into an offscreen sRGB texture at the requested size and reads
it back. Screenshots are therefore independent of the window: any size up to 7680 x 4320 can be captured from a
small window or from headless mode. A screenshot at a different size temporarily re-creates the render targets.

## Limitations of the current renderer

Stated plainly, so nobody has to discover them:

- Stylised look: flat-coloured procedural materials, no textures anywhere, blocky mid-distance trees.
- Direct sun light and sky ambient only. No global illumination, no ambient occlusion pass, no reflections of the
  scene, no local lights.
- Frustum and distance culling only; no occlusion culling.
- MSAA only; no temporal anti-aliasing, so thin distant geometry shimmers in motion.
- Night is brightened rather than dark.
- Clouds, stars and the sun disk are painted on the sky.
- Tone mapping and exposure are tuned by eye, not physically calibrated.

All of these are targets of the rebuild described in the [README roadmap](../README.md#roadmap).
