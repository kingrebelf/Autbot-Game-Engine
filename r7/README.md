# r7: night-and-haze

Branch `night-and-haze` at **5a1b8c7** ("Night toe lift: moonlit land no longer crushed to black by the display curve"), rendered 2026-12-18 on the Max AI server, Tesla V100S GPU 3 (PCI 8a:00.0), Vulkan, headless.
Release build 196 s. Every shot: `autbot shot --preset high --size 1920x1080 --no-audio`, default scene, JPEG quality 88.

| Shot | Extra flags | Engine ready | Render | Mean brightness (r6) |
|---|---|---|---|---|
| night | `--time 23` | 17.8 s | 2.0 s | 27.0 (10.5) |
| night_open | `--time 23 --cam 0,0,400,30,-10` | 2.8 s | 1.3 s | 37.1 (27.7); sky half 59.4, land half 14.9 |
| aerial | `--time 15 --cam 0,0,400,30,-25` | 2.5 s | 1.0 s | 99.1 (99.1), unchanged |
| forest_noon | `--time 12` | 2.4 s | 1.1 s | 75.5 (75.5), unchanged |
| forest_golden | `--time 17.6` | 5.7 s | 1.3 s | 69.0 (69.0), unchanged |

Every run saved its picture, then exited with a segmentation fault (rc 139), as in r4 to r6.
