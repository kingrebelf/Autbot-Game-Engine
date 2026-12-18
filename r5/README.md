# r5: night-and-haze

Branch `night-and-haze` at **317c9bd** ("Brighter night fill, steadier night exposure, 40 km day haze"), rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Release build 156 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 88.

| Shot | Extra flags | Engine ready | Render | Mean brightness (r4) |
|---|---|---|---|---|
| night | `--time 23` | 31.3 s | 42.6 s (first run compiled pipelines) | 5.9 (0.4) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 2.5 s | 1.3 s | 23.3 (5.0); sky half 42.8, land half 3.8 |
| aerial | `--time 15 --cam 0,0,400,30,-25` | 2.4 s | 1.1 s | 96.7 (95.1) |
| forest_noon | `--time 12` | 2.4 s | 1.0 s | 75.4 (75.3) |
| forest_golden | `--time 17.6` | 2.4 s | 1.4 s | 69.0 (69.2) |

Every run saved its picture, then exited with a segmentation fault (rc 139), as in r4.
