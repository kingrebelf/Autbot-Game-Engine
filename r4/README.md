# r4: night-and-haze

Branch `night-and-haze` at **a2ca378**, rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Release build 162 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 90.

| Shot | Extra flags | Engine ready | Render |
|---|---|---|---|
| night | `--time 23` | 32.1 s | 38.2 s (first run compiled 20 pipelines) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 2.8 s | 1.2 s |
| aerial | `--time 15 --cam 0,0,400,30,-25` | 2.9 s | 1.1 s |
| forest_noon | `--time 12` | 2.5 s | 1.0 s |
| forest_golden | `--time 17.6` | 2.4 s | 1.3 s |

Every run saved its picture, then exited with a segmentation fault (rc 139); the baseline build at 27a31cd exited cleanly.
