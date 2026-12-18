# r9: night-and-haze, night lift by distance

Branch `night-and-haze` at **1a6f2fe** ("Night lift by distance: far moonlit land lighter, near canopy shade stays dark"), rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Only shaders/postfx.wgsl changed since r8 (9a1cb99); incremental release build 95 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 88.

| Shot | Extra flags | Mean (r8) | Darkest 5% (r8) | Darkest 1% (r8) |
|---|---|---|---|---|
| night | `--time 23` | 14.2 (24.3) | 2 (7) | 1 (3) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 35.3 (35.3); sky half 57.8, land half 12.7 (same) | 1 (1) | 1 (1) |
| forest_noon | `--time 12` | 75.5, identical to r7 | | |

Each shot: engine ready in about 2.7 s, render about 1.1 s. All three exited with a segmentation fault (rc 139) after saving, as in r4 to r8.
