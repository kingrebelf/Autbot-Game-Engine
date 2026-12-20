# Build captures and regression checks

`capture_build`, `compare_builds` and `list_builds` record what a build looks like and how fast it runs, and
compare two builds view by view, so a change that breaks the picture or slows a frame is caught before it ships.

| Tool | What it does |
| --- | --- |
| `capture_build {label, views?, views_from?, bench_seconds?, time_of_day?, width?, height?, overwrite?}` | Renders the views, profiles each, writes `builds/<label>/`. |
| `compare_builds {a, b, thresholds?, heatmaps?}` | Per view RMSE, SSIM, changed pixels, a diff heatmap, frame times; flags regressions. |
| `list_builds` | The captured builds with commit and mean frame time. |

None of them change the world. `capture_build` moves the camera and puts it (and the time of day) back afterwards.

## Capturing

```json
{"method": "capture_build", "params": {"label": "before"}}
{"method": "capture_build", "params": {"label": "after", "views_from": "before"}}
```

The default views are made from the current scene: the current camera, four views from the north, east, south and
west and one from above, all looking at the centre of the entities on this body (or the player when there are none),
from a distance that fits their spread. Give `views: [{name, camera: {x, y, z, yaw, pitch, look_at, body, lat, lon,
alt}}]` for your own (the camera fields of `screenshot`), and capture later builds with `views_from` so the views
match exactly. Every view is rendered at `time_of_day` 12 unless you pass another hour, so the light is the same.

Each view is rendered through the normal screenshot path (it waits for streaming to settle), then profiled with
`profile` for its share of `bench_seconds` (default 2; 0 skips timing). The folder holds one PNG per view and
`build.json`:

```json
{
  "label": "after", "unix_time": 1766200000, "engine_version": "0.x",
  "git": {"commit": "bc0cf59a1d2e", "branch": "main", "dirty": false},
  "gpu": "...", "resolution": [1280, 720], "time_of_day": 12, "body": "Terra",
  "entities": {"total": 812, "primitives": 120, "models": 4, "trees": 30, "building_kit": 650, "dynamic": 2, "lights": 40},
  "settings": {...},
  "views": [{"name": "north", "camera": {...}, "image": "north.png", "perf": {"frames": 60, "avg_ms": 14.2, "median_ms": 14.0, "p99_ms": 18.1, "fps": 70.4}}],
  "perf": {"mean_avg_ms": 14.6, "bench_seconds": 2}
}
```

`builds/` is ignored by git.

## Comparing

```json
{"method": "compare_builds", "params": {"a": "before", "b": "after"}}
```

For every view both builds have:

- **RMSE**: root mean square difference of the RGB values (0 identical, 255 opposite).
- **SSIM**: structural similarity of the luminance, the mean over 8x8 windows (1 identical, near 0 unrelated). It
  tolerates small overall brightness changes and reacts to changed shapes and edges.
- **changed_pixels**: the share of pixels where a channel differs by more than 16.
- **heatmap**: `builds/<b>/diff_vs_<a>/<view>.png`, unchanged pixels as a dim grey copy of the scene, changes from
  blue (small) through red to yellow and white (large).
- **perf**: average and 99th percentile frame times and the change in percent.

A view regresses when SSIM is under `ssim_min` (0.97) or RMSE over `rmse_max` (8), or when it is more than
`perf_pct` (10%) and more than `perf_min_ms` (0.5 ms) slower. Pass `thresholds: {...}` to change them. The reply has
`passed`, the `regressions` with a message each, the per-view numbers, the overall frame time change, and notes
(different GPUs or resolutions, views only one build has). Images of different sizes are resized to match.

![Diff heatmap](images/build_diff_heatmap.png)

*The same view at the `low` and `extreme` presets and their heatmap (SSIM 0.785, RMSE 18.3, 41% of pixels
changed): the valley fog and the denser, shaded forest light up; the sky barely changes.*

## Notes

- Frame times only compare on the same machine and GPU; the note says so when they differ.
- Animated things (water, clouds, wind, NPCs) move between captures; for strict comparisons pause the world
  (`set_paused {paused: true}`) and hold the clock (`time_scale: 0`) first.
- On a software renderer (lavapipe) a capture takes minutes; lower `width`/`height` and `bench_seconds`.
- The image maths lives in `src/builds.rs` (`rmse`, `ssim`, `changed_fraction`, `heatmap`) and is unit-tested
  without the GPU.
