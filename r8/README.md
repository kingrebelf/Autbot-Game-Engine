# r8: night-and-haze, night shots only

Branch `night-and-haze` at **9a1cb99** ("Night lift keeps true black and eases less of the contrast curve"), rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Release build 192 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 88.

| Shot | Extra flags | Engine ready | Render | Mean (r7) | 5th percentile (r7) |
|---|---|---|---|---|---|
| night | `--time 23` | 10.9 s | 1.2 s | 24.3 (27.1) | 7 (10) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 2.5 s | 5.9 s | 35.3 (37.3); sky half 57.8, land half 12.7 | 1 (2) |

Both runs saved their picture, then exited with a segmentation fault (rc 139), as in r4 to r7.
