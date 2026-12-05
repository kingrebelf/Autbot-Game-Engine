# Performance

How to measure the engine, the reference numbers, and what each setting costs.

<!-- UPDATE-AFTER-MERGE: re-run every benchmark on the merged build (new presets, render scale,
     Hi-Z culling, new lighting and vegetation all change the numbers), replace both tables below,
     and re-check the bench camera path (it starts at the default spawn, which moves on a planet). -->

## The benchmark

    autbot.exe bench --preset high --size 2560x1440 --frames 900

`bench` needs no window. It starts at the default spawn point, waits until all vegetation is loaded, then flies
a fixed path: 35 m above the ground at 25 m/s, weaving 200 m from side to side and slowly turning, looking
slightly down across the canopy. Every frame runs the full simulation step and all render passes into an offscreen
texture, then waits for the GPU to finish before the next frame starts. The time per frame therefore includes CPU
and GPU work but not presentation or vertical sync.

Output:

    bench 2560x1440 on NVIDIA GeForce RTX 4090 (Vulkan): avg 7.59 ms (132 fps), median 7.27 ms, p99 10.32 ms, instances resident 697168

| Field | Meaning |
| --- | --- |
| `avg` | Mean frame time, and the frame rate it corresponds to. |
| `median` | The middle frame time; less affected by hitches than the mean. |
| `p99` | 99 % of frames were faster than this. Shows streaming hitches. |
| `instances resident` | Vegetation instances in GPU memory at the end of the run. |

Options: `--frames N` (default 600; 900 frames is 15 seconds of flight), `--size WxH` (default 1600x900),
`--preset`, `--set key=value`, `--scene`. The benchmark does not open the agent API, so `--port` is not needed.

`bench.bat` runs the high and ultra presets at 2560 x 1440 for 900 frames each and waits for a key.

### Getting numbers you can trust

- Close other programs that use the GPU. Run each configuration two or three times and keep the best; a single
  run can be 5 to 10 % off.
- Compare like with like: same resolution, preset, frame count and driver.
- Do not pass `--scene` unless you mean to: a scene's settings replace the preset
  (see [GETTING_STARTED.md](GETTING_STARTED.md#order-of-precedence-at-start)).
- The path depends on the seed and the spawn point. Numbers from different seeds are not comparable.

## Reference numbers

Hardware: NVIDIA GeForce RTX 4090, AMD Ryzen 9 9900X3D (12 cores), Vulkan, Windows 11. Version 0.1.0.

**Baseline** (the figures the rebuild is measured against), 2560 x 1440, 900 frames:

| Preset | Frame time | Frame rate |
| --- | --- | --- |
| `high` | 7.77 ms | 129 fps |
| `ultra` | 14.95 ms | 67 fps |

The project's target is that `high` stays near 120 fps on this hardware; features that cost more belong
behind a setting or a higher preset.

**All presets**, measured for this documentation (single runs, same machine, other workloads were sharing the
GPU, so treat differences of a few percent from the baseline as noise):

| Preset | Resolution | avg | median | p99 | Instances loaded |
| --- | --- | --- | --- | --- | --- |
| `low` | 2560 x 1440 | 3.67 ms (272 fps) | 3.59 ms | 4.86 ms | 153,000 |
| `medium` | 2560 x 1440 | 5.80 ms (172 fps) | 5.64 ms | 7.66 ms | 327,000 |
| `high` | 2560 x 1440 | 7.59 ms (132 fps) | 7.27 ms | 10.32 ms | 697,000 |
| `ultra` | 2560 x 1440 | 13.84 ms (72 fps) | 13.37 ms | 17.42 ms | 1,501,000 |
| `high` | 1920 x 1080 | 7.16 ms (140 fps) | 6.99 ms | 9.39 ms | 697,000 |

Two things stand out. Dropping from 1440p to 1080p saves only 6 %, so on this card the frame is not limited by
pixel count. And frame time follows the number of loaded instances closely: the cost is dominated by per-instance
work (the culling pass and vertex processing of vegetation in the main view and four shadow cascades).

## What costs what

| Setting | Effect on cost |
| --- | --- |
| `tree_distance` | The main lever. Loaded trees grow with the square of the distance; the culling pass visits every loaded instance slot each frame whether visible or not. |
| `lod0`, `lod1`, `lod2` | Larger values keep more trees at high-triangle LODs. `lod0` matters most: a LOD0 tree has 2,200 to 5,200 triangles, a LOD1 tree 200 to 330. |
| `shadow_distance`, `shadow_resolution` | Vegetation is drawn again for each of four cascades. A longer distance puts more trees in the cascades; resolution mostly costs fill rate and memory (4 x 4096 x 4096 x 4 bytes = 256 MB on ultra). |
| `ground_distance` | Ferns, bushes and rocks are numerous (four times the cell density of trees). |
| `grass_distance` | Cost grows with the square of the radius; the compute pass evaluates the terrain function once per grass cell per frame. |
| `msaa` | 4x multisampling of the HDR target. Only changeable at start-up. |
| Resolution | Small effect on a high-end card, larger on integrated or older GPUs. |
| Entities | One draw call each in the main pass and three shadow passes. Thousands are fine; tens of thousands are not. |
| Scripts | Run on the main thread every frame. |

For a slower machine, in order of effect: `preset low` (or `medium`), a smaller window, then
`set shadow_distance 200` and `set grass_distance 0`.

## Memory

GPU memory is dominated by fixed pools that depend on settings, not on where you are:

| Pool | Size on `high` | Size on `ultra` |
| --- | --- | --- |
| Vegetation instance pool | 42 MB | 113 MB |
| Visible-instance lists (11.3 million entries) | 45 MB | 45 MB |
| Shadow maps (4 cascades, 32-bit depth) | 64 MB | 256 MB |
| HDR colour + depth at 2560 x 1440 with 4x MSAA | about 210 MB | about 210 MB |

The executable is about 20 MB and the engine has no data files.

## Start-up and streaming

- The engine is ready in well under a second (tree meshes are generated at start, about 0.05 s).
- Loading all vegetation around a new position (1,900 tiles, 750,000 instances on the high preset) takes about
  0.2 s on the 12-core reference CPU; tiles are
  generated on all cores and at most 48 are uploaded per frame, so trees appear within a few frames of arriving.
- A terrain edit or a change of `tree_distance` reloads all vegetation in range, with the same cost.

## Measuring from a running game

- The HUD (F1) shows frames per second and frame time averaged over the last 60 frames, plus loaded tiles,
  instances, terrain nodes and draw calls.
- The window title shows the frame rate.
- `get_state` returns `fps`, `frame_ms`, `render` and `streaming` for agents. In headless mode `fps` reflects the
  idle loop, not rendering speed; use `bench` instead.
- The window runs without vertical sync by default, so the frame rate is not capped. Start with `--set vsync=true` to cap it.
