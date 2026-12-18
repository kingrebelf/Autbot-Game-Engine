# r6: night-and-haze

Branch `night-and-haze` at **9cdf5d4** ("Moonlight three times stronger, day haze at a real 40 km visibility"), rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Release build 161 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 88.

| Shot | Extra flags | Engine ready | Render | Mean brightness (r5) |
|---|---|---|---|---|
| night | `--time 23` | 24.3 s | 9.0 s | 10.3 (6.1) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 2.5 s | 1.8 s | 27.6 (23.5); sky half 51.2, land half 4.0 |
| aerial | `--time 15 --cam 0,0,400,30,-25` | 2.7 s | 1.1 s | 99.1 (96.7) |
| forest_noon | `--time 12` | 3.2 s | 1.1 s | 75.5 (75.4) |
| forest_golden | `--time 17.6` | 2.6 s | 1.4 s | 69.0 (69.3) |

Every run saved its picture, then exited with a segmentation fault (rc 139), as in r4 and r5.
