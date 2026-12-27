# Performance

How fast the engine is, how it gets there, how to measure it yourself and what to change when it is too slow.

![The extreme preset: trees to 16 km](images/preset_extreme.jpg)

## Contents

- [Measured frame times](#measured-frame-times)
- [Measuring it yourself](#measuring-it-yourself)
- [How the engine stays fast](#how-the-engine-stays-fast)
- [Making it faster](#making-it-faster)
- [Memory](#memory)
- [Start-up time](#start-up-time)

## Measured frame times

NVIDIA RTX 4090, 2560 x 1440, the `cruise` benchmark (a flight low over the forest of the home planet), 600 frames,
release build, VSync off.

| Preset | Trees drawn to | Average frame | Frames per second | Vegetation instances in memory |
| --- | --- | --- | --- | --- |
| low | 1.5 km | 5.56 ms | 180 | 0.14 million |
| medium | 3 km | 6.30 ms | 159 | 0.44 million |
| high | 5 km | 7.12 ms | 140 | 1.2 million |
| ultra | 10 km | 10.16 ms | 98 | 4.3 million |
| extreme | 16 km | 12.59 ms | 79 | 10.5 million |

How these were measured: the `high` and `ultra` rows were measured on an idle GPU. The `low`, `medium` and
`extreme` rows were measured in a separate session on the same machine with the same command, while the desktop
used about 16 % of the GPU; in that session `high` came out at 6.93 ms and `ultra` at 9.44 ms, so the two
sessions agree within about 7 %. Instance counts are from the second session.

These numbers are from the first releases, before ray tracing, towns and the present woods and skies. The README's
[Graphics](../README.md#graphics-ray-tracing-global-illumination-textures-lights-and-weather) section has a later one
with ray tracing.

### December 2026: 17 to 37 % less time a frame

NVIDIA Tesla V100S (it has no ray tracing), 2560 x 1440, preset `high`, 600 frames, two
runs each taken in turn with the showcase scene of that time, before (main at 6f0208d) and after the work listed in
[How the engine stays fast](#how-the-engine-stays-fast). A benchmark frame is CPU and GPU time one after the other.

| Flight | Average frame | GPU | Slowest 1 % of frames |
| --- | --- | --- | --- |
| `cruise`, over woods | 37.6 -> 26.4 ms | 28.4 -> 17.2 ms | 51 -> 40 ms |
| `fastfly` | 50.1 -> 31.7 ms | 35.4 -> 21.9 ms | 70 -> 45 ms |
| `walk`, in the woods | 30.2 -> 25.0 ms | 22.3 -> 17.7 ms | 39 -> 33 ms |
| `cruise` over open ground, no scene | 31.3 -> 26.1 ms | 21.6 -> 19.3 ms | 42 -> 33 ms |

The after column also pays for the new sky, light and woods that landed at the same time. The other presets in
`cruise`, after: `low` 17.6 ms, `medium` 21.9 ms, `ultra` 35.6 ms.

**Is wgpu the limit?** No. Of a 32 ms frame, wgpu itself took about 2 ms of CPU time (finishing the command buffers);
22 ms were the GPU's own work, which would take as long under any API. The counters wgpu adds to shader loops were a
further 1.3 to 1.8 ms, and they are off now. So the renderer stays on wgpu.

### A full city street

NVIDIA RTX 4090, 1920 x 1080, preset `high` with ray tracing on: a downtown street of a city of 227,000 people at
8:24 in the morning, the crowd and traffic of the rush hour complete. 400 frames a view, two runs of each build in
turn on a quiet PC.

| Build | Average frame | GPU part of it |
| --- | --- | --- |
| a332f9d1 | 28.7 to 31.1 ms | 9.4 to 9.6 ms |
| 1c16ada7, with most per-frame walks over all entities taken out, among other changes | 25.6 to 27.4 ms | 8.9 to 9.4 ms |

A benchmark frame is again CPU and GPU time one after the other. In the game window the two overlap: the last frame is
drawn while the world takes its next step (`render_thread`). Standing in a big office on the same PC, `bench --live`
gave 17.0 ms with it and 23.2 ms without.

![The low preset from the same spot](images/preset_low.jpg)

## Measuring it yourself

### The benchmark

    autbot.exe bench --preset high --size 2560x1440 --frames 600 --path cruise

It renders off-screen (no window), flies a fixed path and prints the settings in effect, the streaming state, what was drawn,
average, median and 99th-percentile frame times, GPU time per stage and CPU time. Options:

| Option | Meaning |
| --- | --- |
| `--frames N` | frames to time |
| `--path cruise`, `fastfly`, `walk` or `dig` | a steady low flight, a fast one that stresses streaming, or eye height at walking pace (sees near detail), or that walk with a small hole dug ahead every second and a half. `walk` with `--cam x,z,height,yaw,pitch` holds that height, yaw and pitch while walking east, for frames in motion that look at one thing |
| `--views "x,z,height,yaw,pitch;..."` | measure several places in one run instead of flying the path: at each one the camera goes straight on at 1.5 m/s (or `--speed`), and with `--out` each saves its own picture (`FILE_0.png` ...). `@key=value` after a view changes a setting for that view only, so `"300,2350,1.7,180,0;300,2350,1.7,180,0@glass_refraction=false"` compares a setting in one place |
| `--dump N` | with `--out`, save the last N frames as rendered in motion (`FILE_000.png` ...) |
| `--live` | time frames as in play: the graphics card works beside the processor and at most two frames behind it, and drawing runs beside the world's next step. Without it every frame waits for the card, so processor and card add up |
| `--speed N` | flight speed in m/s |
| `--at LAT,LON` | start the path at this latitude and longitude instead of at the scene's spawn (a fixed view, so builds compare like for like even when a scene's spawn moves) |
| `--out FILE.png` | also save the last frame as an image |
| `--preset`, `--size`, `--set key=value` | as for playing |

`bench.bat` runs the `high` and `ultra` presets at 2560 x 1440 with 900 frames each.

**Benchmarking the start world.** Bench `scenes/showcase.json` from a fixed view:
`autbot bench --scene scenes/showcase.json --at 4.2,-35 --preset high --size 2560x1440 --frames 600`. `--at` is a
latitude and longitude: this flies over forest and savanna east of the towns, at a time when it is day; without it the
bench starts at the spawn. The start world moved to simulated land in December 2026, so numbers from before that are of
another place and cannot be compared.

For a fair number: close other programs that use the GPU, and run it twice (the first run after a build is slower while shaders are cached).

The last lines name the eight slowest frames, what each spent more time on than a usual frame, and what was loaded in
it: start there when a flight stutters. `AUTBOT_BENCH_CSV=<file>` writes every timer of every frame as a table, which
shows patterns (a spike every 20 frames, say). A busy machine makes random slow frames: a cause in the engine shows in
the same frame of every run.
`AUTBOT_RENDER_WAITS=1` (with `--live` or in the game) prints which code had to wait for the renderer while it was
drawing: nothing in `Engine::update` should ask for it every frame (`src/render_ahead.rs`). The setting
`render_thread=0` draws on the main thread, to compare.
Each slow frame also says how long its thread ran before it waited for the graphics card ("its thread ran 12.0 of 81.8
ms"). A thread that hardly ran was kept waiting by a lock, the system or another program, and the timer with the long time
is only where it stood. Many page faults at the same moment point to memory.
"memory -311.9 MB (300.0 given back)" is freed memory on its way to the system. A thread of the engine's own does that every
few seconds, 4 MB at a time (`src/memory.rs`); `MIMALLOC_PURGE_DELAY=1000` leaves it to the allocator, to compare.
Where several programs share one graphics card, `AUTBOT_BENCH_LOCK=<file>.lock` lets a benchmark load its world beside
them and wait for the file's lock (`flock`) only before it measures.

A city view starts with empty streets, and people take some 15 seconds to arrive. Give the same view four times
(`--views "V;V;V;V"`) and compare the last two. Compare two builds only where steps that have nothing to do with the
change took equally long, such as `finish post`: if they did not, the machine was busy.

### What a change costs

Bench both builds over the same `--views`, one after the other on the same machine, and compare the two outputs:

    python3 tools/frame_cost.py old.txt new.txt [old2.txt new2.txt ...]

It lists the passes and timers that changed, view by view. A machine with other work, or a graphics card that has
clocked down, is slower in everything, which is easily taken for the fault of the change. So the script looks at steps
that do the same work in every build (the sky's tables, the post-processing commands): it corrects the graphics card's
times by them, and says when a run was disturbed so much that it should be repeated.

### From an agent

`profile {"frames": 120, "width": 2560, "height": 1440}` renders frames off-screen from the current camera and
returns average, median and 99th-percentile times plus render statistics. It works in headless mode.
`stages` breaks the frame down: `gpu_ms` per render pass (on GPUs with timestamp queries) and `cpu_ms` per CPU step,
including the simulation (`sim player`, `sim scripts`, `sim npcs`, `sim destruction`, `sim audio`). Run it before
and after a change and compare the stages to see what got slower.

### While playing

`F3` shows the HUD: frames per second, frame time, resident instances and streaming state. The value during the
first second after start is not representative.

## How the engine stays fast

| Technique | What it does | Setting |
| --- | --- | --- |
| GPU-driven drawing | Instances live in GPU memory. Compute shaders cull them and write the draw lists; the CPU issues a fixed, small number of indirect draw calls however many trees are visible. | |
| Tile culling first | Whole vegetation tiles (up to 1,024 instances each) are rejected before any instance is looked at. | |
| Hi-Z occlusion culling | A depth pyramid is built from each finished frame. In the next frame, tiles and instances that lie behind what was drawn (a hill, the forest edge) are skipped. | `occlusion_culling` |
| Levels of detail | Full mesh, reduced mesh, crossed impostor, single billboard: a distant tree costs 2 triangles instead of tens of thousands. | `lod0`, `lod1`, `lod2` |
| Far thinning | Trees smaller than a few pixels are thinned out and the survivors enlarged. | `tree_thin_pixels`, `tree_thin_min_keep` |
| Depth pre-pass | The nearest vegetation is drawn to depth first, so the expensive leaf shading runs once per pixel instead of once per overlapping leaf. | `depth_prepass_lods` |
| Shadow scheduling | Only the nearest shadow cascade is redrawn every frame; the others every 2nd or 4th frame. | `shadow_update_near/mid/far` |
| Shadow casters by what they shade | A plant or prop is left out of a cascade when its shadow, swept away from the sun as far as the cascade is read, cannot touch anything the camera sees. The picture does not change (by day at most 4 of 255 on single pixels, against drawing every caster). | `shadow_caster_culling` |
| One draw call per pass | All plant meshes of a pass go in one multi-draw, and so do its entities, in an order that puts the nearest first. | |
| Empty card pixels | Far trees are cards that are mostly empty: the empty part is thrown out before it is lit. | |
| Canopy map | The map of the crowns overhead (it shades the forest floor) is redrawn every 20 frames or so, from a plant list of its own that holds only what the map covers, in a frame that draws neither the second nor the far shadow cascade. The far cascade takes turns with the second one too, so no frame has all the shadow work. | `sky_occlusion` |
| Cheaper shadow casters | Shadows use lower levels of detail, and casters too small to matter are skipped. | `shadow_lod_bias`, `shadow_far_lod_bias`, `shadow_min_texels` |
| Deep water | The floor of a sea or lake is not shaded where the water over it hides it (about 12 m down in cool seas and 35 m in clear warm ones, or 130 m off for an eye under water), nor is the sky seen through that much water, and the moving light patterns are worked out only as far as they show. | |
| Editing the ground | An edit made in play (`edit_terrain`, `dig`, its undo) renews only what is in its reach: the plant tiles near it are grown again behind the scenes and swapped when ready, and only the entities and ground nodes there are placed anew. (After more than 16 in one frame everything is.) The graphics card is sent the new edits, not the whole list, and at most eight changed plant tiles grow again at a time. | |
| Threads in play | What a frame waits for runs on the frame's own threads. The minimap is drawn on at most four side threads: on all cores, each redraw held a flight up by 10 to 20 ms. | |
| Biome lookup | A place's look is mixed from the table of biomes. Most places lie in the heart of one cell of it, so the neighbouring cells, and the special places (shores, mires, lava), are read only where they count. | |
| No loop counters | wgpu adds a counter to every loop of a shader, to end loops that never would. The engine's own loops all end, so on Vulkan and Metal the counters are left out and the driver can unroll short loops. `AUTBOT_SHADER_CHECKS=1` puts them back, to find a shader that hangs. | |
| Half-size clouds | The clouds are marched at half the picture's width and height, only where last frame's depth shows open sky, and blended up through a small filter that also takes the speckle off their edges. On a Tesla V100 at 2560 x 1440 the sky went from 4.3 ms to 1.7 ms in the `cruise` benchmark. | |
| Half-resolution mist | The volumetric pass runs at half resolution. | `mist` |
| Still entities keep their place | Where an entity stands on the curved planet, and its turn and size, are worked out when it changes and kept from frame to frame; most of a city never moves. | |
| Entities on the frame's threads | Placing, choosing, sorting and culling entities, the check of the collision index against them and the search for animated ones run on the frame's threads. | |
| Drawing beside the world | In the game window a frame is drawn on a thread of its own while the world takes its next step. | `render_thread` |
| Only what changed | The solid things people walk into, the navigation map and others hear which entities changed instead of going through all of them each frame (`src/follow.rs`). | |
| Moving meshes take turns | People and other moving meshes more than 15 m away have their ray tracing shape renewed in turn, not every frame. | `raytracing` |
| Commands in pieces | The frame is recorded in four pieces (up to the shadows, the main pass, glass, post). wgpu checks and translates what was recorded when a piece is finished, and the pieces are finished side by side. | |
| Lamp shadow maps | On GPUs without ray tracing, only the entities a chosen lamp reaches are looked at to see whether its shadow map is still good. | `local_shadow_maps` |
| Ray tracing: what moved | The list of what can be hit is compared with the one last built, place by place, and only the places that differ are written; each mesh is looked at once however many entities use it. | `raytracing` |
| Memory from its own pool | The engine uses the mimalloc allocator: a frame asks for megabytes and gives them back, and the system allocators passed those to and from the kernel every time. | |
| Built ground | A ground pixel in a town asks dozens of terrain edits whether it lies on a pad or a road; as only the strongest answer counts they are read without putting them in order first. Grass is not worked out where an edit cleared the ground. | |
| Render scale | The scene can be rendered below the window's resolution and scaled up. | `render_scale` |
| Background streaming | Tiles are generated on worker threads, nearest first, into a fixed memory pool. | `tree_distance` |
| Plant tiles: new ones only | When the camera has moved, only tiles at the edge of what the last look covered are checked; the climate a tile's plants are coloured by comes with it from the worker thread that made it. | |
| Ground looked up ahead | The height bounds of ground patches are worked out on other threads for the place the camera will be in a third of a second, in every direction, so neither a turn nor a fast flight makes a frame wait for them. | |
| Water bed cache | The water's vertices read the ground under them (depth, river level and flow) in both of the water's passes. That is kept per water patch like the ground's vertices; the swell and surf, which move, are still worked out every frame. | `ground_cache` |
| Entity selection | Entities smaller than a pixel and a half on screen are not drawn (they dissolve out just above that); past the budget the largest on screen are kept. | `entity_min_pixels`, `entity_budget` |
| Entity culling | Entities (a town is thousands of building parts) are tested against the main view and each shadow cascade on the CPU; only those a view can see are drawn in it, and only casters big enough in a cascade go into it. | `entity_shadow_pixels`, `shadow_min_texels` |
| Grass prep on the move only | The grass's tufts are stored against the world and keep their place in the buffer while the grid covers them, so a step works out only the cells it brings in, plus one row in eight. | `ground_cache` |
| Terrain level of detail | Six quadtrees on the cube-sphere; patch size grows with distance. | |
| Ground cache | The ground's shape is worked out in the vertex shader from the planet's recipe, which costs far more than drawing it. Each ground patch's finished vertices are kept on the GPU between frames; only new patches, and those the camera has moved against by a few percent of their distance, are worked out again. The main view and all four shadow maps read the same kept vertices. On a Tesla V100S at 2560x1440 `high` this took a cruise from 67 ms to 30 ms a frame with the same picture. | `ground_cache` |

Details of the vegetation path are in [VEGETATION.md](VEGETATION.md), of the passes in [RENDERING.md](RENDERING.md).

## Making it faster

In order of effect:

1. **Lower the preset** (`Esc` menu, or `preset medium`). `tree_distance` is the largest single cost in both
   time and memory.
2. **`set render_scale 0.75`** renders 56 % of the pixels; TAA and sharpening hide most of the difference. This
   helps most at high resolutions and on integrated graphics.
3. **Shadows:** `set shadow_resolution 1024`, `set shadow_distance 300`, or raise `shadow_update_far`.
4. **Ground detail:** lower `grass_distance` and `ground_distance`.
5. **Effects:** `set mist 0`, `set ao 0`, `set bounce 0`, `set sky_occlusion 0` each remove a pass or part of one.
6. **`set msaa 1`** (needs a restart). With TAA on, 4x MSAA adds little.

To see what a change does, run `bench` with `--set`, for example
`autbot.exe bench --preset high --set render_scale=0.75 --frames 600`.

If the frame rate is capped at your monitor's refresh rate, VSync is on (`Esc` menu).

### Entities: world streaming

The entity list is walked every frame (colliders, physics, the draw list), so its length is a cost whatever is on
screen. World streaming keeps it to the cells near the camera: with 50,000 cubes spread over 20 km the CPU per frame
went from 27.0 ms (all live) to 1.8 ms (about 230 live), and stays flat as the camera flies across. See
[WORLD_STREAMING.md](WORLD_STREAMING.md#measured).

## Memory

Vegetation memory is reserved when `tree_distance` changes, and grows with its square. On the `high` preset the
pool has about 8,800 tile slots (144 MB of instance data) and the visible lists another 135 MB. `ultra` and
`extreme` need several times that (memory use on those presets was not measured for this page).

On bodies smaller than Terra the same tree distance needs a larger pool, and with `ultra` or `extreme` values
the engine can ask for more than the graphics API allows and stop. Use `high` or lower before leaving Terra; see
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#known-problems).

## Start-up time

On the test machine the engine is ready about 1.5 seconds after launch: about 0.7 s to generate the textures and
0.5 s to bake the tree impostors, the rest for meshes and GPU set-up. Vegetation around the start position then
streams in over the next second or two. The first launch after a build or a driver update takes longer while
the driver compiles shaders.

Three things keep the start short:

- **The generated textures are kept on disk.** They depend on the engine's build alone, so they are written to
  `cache/textures-<build>.bin` in the game's folder (about 1.3 GB) and read back on the next start. A new build
  makes new ones and removes the old file. `AUTBOT_TEXTURE_CACHE=0` in the environment turns this off;
  `AUTBOT_CACHE_DIR` moves the folder. Deleting the folder is always safe.
- **Shader pipelines are made when first used.** A world draws with under half of the terrain and water
  pipelines (with or without the shape field, from the ground cache or without it). The ones a frame needs are
  made together on all cores, the rest of the set in use on a background thread.
- **What a start waits for.** The game window opens when the start scene's `build` list has run, the plants within
  `forest::NEAR` (2.5 km) stand, the shaders are there and 30 frames have come steadily (`splash::LoadProgress`; the log
  says `world loaded and steady ...`). Woods farther out grow on during play, the nearest first and on half the threads.
  The splash is drawn by a thread of its own (`splash::Curtain`), which holds the window's surface until then; the world
  is drawn to a texture nobody sees. Code that takes seconds during loading says so with `splash::step(name, to, secs)`.
  Until play begins, the threads that otherwise step back for the frame run at normal priority (`robust::hurry`).
  Coastal City (a saved scene of 544 MB) on an RTX 4090 with ray tracing, launch to play: 14 s instead of 74 to 79 s; with
  24 busy loops on its 24 cores 23 s instead of 86 s. Frame times downtown did not change.
- **Compiled pipelines are kept on disk** where wgpu can (Vulkan): `cache/pipelines-<gpu>-<build>.bin` in the
  game's folder, read back into a wgpu `PipelineCache` that every renderer pipeline is made through, and written
  again when new pipelines were made (after the first frame's set, when the background set is done, at exit).
  Drivers keep caches of their own, but how much and when is up to them; the start-up log says
  `pipeline cache: ... (N KB from an earlier run, M KB taken by the driver)` and `made N pipeline(s) in Xs (pipeline
  cache on)`; M far below N means that the driver refused the file, which is then written anew. A new build starts
  from the newest file of another build, up to 128 MB, and removes the old ones. The pipelines
  of the first frame are made on threads beside the loading of the world (`pipecache::Makers`): those of every frame from
  the moment the renderer is there, the ground's as soon as a scene's bodies are known (`Renderer::start_pipelines`). The
  first picture waits for what is missing (`the first picture waited Xs for N pipeline(s)` in the log); in the game window
  the splash goes on moving until then. `RUST_LOG=autbot::pipecache=debug` logs how long each one took.
  What counts is how often the big functions are called in a shader, not how often they run: the driver writes a function
  out at every call. Five calls of `terrain_height` made the small shader that places the grass take 86 s on a V100; one call
  in a loop takes 35 s, with the same picture and frame time.
  Time the frame after such a change all the same: the same trick in `room_light` (lighting.wgsl), a loop round one call for
  a pixel's two rooms, cost every pixel of the entities, 0.7 ms of a street on a V100, saved no compile time, and was taken back. To compare two
  states of a shader use one binary, one saved city and `AUTBOT_SHADER_DIR`: a city that is planned at load differs
  from build to build.
  `AUTBOT_PIPELINE_CACHE=0` turns it off, `AUTBOT_CACHE_DIR` moves it.
  DirectX 12 has no such cache in wgpu: there only the driver's own applies. The shader texts themselves are the
  same from run to run (test `module_sources_are_the_same_every_time`); `AUTBOT_DUMP_SHADERS=<folder>` writes
  every scene module as `<label>-<fingerprint>.wgsl`, so two runs can be compared file by file.
- **Towns are built on all cores.** Clearing the trees from a town's ground and reading its height grid were most
  of the time a scene's `build` list took. Planning is quick as well: the road router weighs only the cells near
  a building or an old road against it, and a plot is checked only against the stretches of road beside it.
- **A frame does not wait for a rare ground shader.** Until the slimmer pipeline of a kind of ground is ready, the
  full one draws it: the picture is the same.
- **Mesh clusters on demand.** Building parts are cut into clusters only when `meshlets` is on.

## Entities at city scale

The target is a city district: hundreds of buildings made of tens of thousands of kit parts, props and residents.
`src/ent_draw.rs` holds the two pieces that make that drawable.

**Selection by projected size.** The renderer used to draw the 16,384 entities nearest the camera, which spent the
budget on the kerb stones beside you and dropped the tower across the river. Each instance now gets its projected
diameter in pixels (its mesh's bounding radius, worked out when the mesh is added, times its largest scale, over its
distance, against the camera's pixel size). Instances under `entity_min_pixels` (default 1.5) are left out. Between
that and twice it they dissolve: `model[0].w` of the instance (unused by an affine matrix) carries how far, and
`shaders/entity.wgsl` `fs_fade` leaves out that share of pixels with a dither that moves every frame, which TAA turns
into a fade. The dissolving instances are drawn last with their own pipeline, so the discard does not cost the solid
ones early depth testing. If more than `entity_budget` (default 131,072) are left, the largest are kept. The
selection ignores view direction, so a building behind the camera still casts its shadow into view; each view then
culls against its frustum. Skinned and soft-body meshes have no bound and are always drawn.

**Shadow casters.** An entity goes into shadow cascade c only if it covers `shadow_min_texels` of that cascade's
texels (the vegetation's rule; the far cascades' large texels make it stricter) and is at least
`entity_shadow_pixels` (default 3) across on screen; into the far cascade (from a third of `shadow_distance` on) only
if it is 6 m or more across. Casters do not dissolve in the shadow pass (it has no fragment
shader); a small caster's shadow appears or goes at once, at a size where it covers a texel or two.

**Growable instance buffer.** The instance buffer starts at 16,384 and doubles (new buffer and bind group) when a
frame hands over more, up to 1,048,576 instances (96 MiB) or less where the GPU's storage bindings are smaller.

**Mesh arena.** All entity meshes share one vertex and one index buffer. Adding a mesh used to rebuild both from a
CPU copy of everything (170 ms for one glTF with a 3,200-entity town loaded, on lavapipe; about a third of a second
in the field), so meshes could not be added while playing. Now ranges are sub-allocated: a new mesh is written on its
own, and a full buffer doubles with one GPU-side copy of its contents. Removed meshes return their ranges to free
lists (best fit, neighbours merged, the top lowered); nothing moves, so ranges stay valid and there is no
compaction. CPU skinning (`write_entity_vertices`) writes into its range on the GPU only; the GPU copy on growth keeps
the latest pose. `render.entities.arena_bytes` gives bytes used and allocated.

**Reading it.** `get_state` and `profile` report `render.entities`: `submitted`, `too_small`, `over_budget`,
`selected`, `fading`, `shadow_casters`, `drawn` and `draws` (camera view), `drawn_shadow`, `draws_shadow`,
`instance_capacity`, `instance_ceiling`, `arena_bytes`, `arena_grows`; `render.mesh_add_ms` and `mesh_add_max_ms`
time mesh additions. The HUD shows an `entities` line.

**Measured** (lavapipe software Vulkan, 4 cores, 1280x720, `low` preset; 99,856 one-metre cubes on a 2 km grid
plus 12 towers 40 m tall, camera 120 m up at the grid's south edge). Before: the nearest 16,384 cubes drawn up to a
hard edge, the towers (farther than that) missing; 855 draw calls, 586 to 608 ms a frame. After: 9,281 kept (90,587
under 1.5 px, 8,220 of the kept dissolving), 7,329 drawn in the view in 89 entity draws, every tower drawn; 739 draw
calls, 566 to 580 ms a frame. With `entity_min_pixels: 0` all 99,868 are kept (the buffer grew to 131,072), 87,158
drawn, 691 ms a frame: the entity stage's GPU time doubles (112 ms to 223 ms). Selecting 100,000 instances takes
about 7 ms of CPU on this machine (`ent_draw` test `select_timing_100k`). With a 3,200-entity town loaded, adding
one glTF mesh took 170 ms before and 0.03 ms after.

**For other passes.** The frame's list (`FrameData::entities`, solid then dissolving, grouped by mesh) comes with
`entity_bounds` (radius, projected pixels, shadow cascades) in the same order. A pass with its own smaller budget,
such as a ray-tracing TLAS, takes `ent_draw::largest_first(entity_bounds, n)`.


100,000 one-metre cubes on a 2 km grid plus twelve 40 m towers: on the old renderer (left) the nearest 16,384 cubes
end at a hard edge and the far towers are missing; now (right) the cubes thin out by size and every tower is drawn.

![before](images/entities_before_100k.jpg) ![after](images/entities_after_100k.jpg)

**Ray tracing.** The TLAS takes the entities that cast a cascade shadow or stand within `rt_distance`, the largest on
screen first, at most 65,536 (`raytrace::RT_ENTITY_BUDGET`), so a dense city cannot crowd plants and terrain out of
its 262,144 instances. The mesh arena always keeps CPU copies of the meshes (the BLAS builder reads the triangles to
leave cut-out leaves out; glass detection, the texture streamer's material lists, Studio picking and placement read
them too), and a growth or a freed range rebuilds the entity BLASes. What is worked out per mesh (glass, textured
materials) is keyed by its range and dropped when the range is freed, since ranges are reused.
