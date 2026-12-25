# Sources of the files in this folder

| File | What | Source | Licence |
| --- | --- | --- | --- |
| `clips.bin` | 69 human motions (idles, walks, runs, sitting, swimming, fighting, farm work...) | Universal Animation Library and Universal Animation Library 2, Standard editions, by [Quaternius](https://quaternius.com) ([itch.io](https://quaternius.itch.io/universal-animation-library)) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) (public domain dedication; no attribution required) |
| `people.bin`: body | The base mesh, its shape targets (sex, age, ancestry, weight, muscle, face, expressions) and joint positions | [MakeHuman](https://static.makehumancommunity.org) (makehuman/data) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |
| `people.bin`: skeleton | The game-engine rig's bone positions and skin weights | [MPFB2](https://github.com/makehumancommunity/mpfb2) (data/rigs/standard; the project's assets are CC0, only its program code is GPL and none of it is used) | CC0 1.0 |
| `people.bin`: skins | The eighteen system skins (young, middle-aged, old; African, Asian, Caucasian; female, male) | MakeHuman system assets | CC0 1.0 (each `.mhmat` says so) |
| `people.bin`: worn things | Clothes, shoes, hats, hair, eyes, teeth, tongue, brows, lashes | MakeHuman system assets | CC0 1.0 (each `.mhclo` says so, and the packer refuses a file that does not) |
| `skin_zones.png`, `skin_zones2.png`, `skin_pores.png`, `skin_lines.png`, `skin_ao.bin` | Zones of the skin (oil, lips, blood, beard, lids), its relief and its openness | Made by this project (`tools/human/skin_maps.py`) from the base mesh and noise | CC0 1.0 |

The patterns, seams, creases, weaves and prints of clothes, and the hats of `hats.rs`, come from no file: they are made in
code (`src/charstudio/human/fabric.rs`, `shaders/entity.wgsl`) and are ours.

`clips.bin` is made by `tools/human/pack_clips.py` from the libraries' glTF clips: each bone's turn from the rest
pose in the parent's frame, 6 bytes a key at 30 frames a second, the pelvis' place in leg lengths, loop flags, ground
speed and the frames each foot is on the ground.

`people.bin` is made by `tools/human/pack_human.py` (with `mhlib.py` and `beard.py`). It is changed a good deal on the way:
genital geometry and texture are left out, plain underwear is painted into every skin, baked light and logos are
removed, single garments are cut out of suits, and the dress, coat, vest, boots, caps and beards are shaped by the
script. No MakeHuman or MPFB program code is used or copied.
