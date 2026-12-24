# Sources of the files in this folder

| File | What | Source | Licence |
| --- | --- | --- | --- |
| `clips.bin` | 69 human motions (idles, walks, runs, sitting, swimming, fighting, farm work...) | Universal Animation Library and Universal Animation Library 2, Standard editions, by [Quaternius](https://quaternius.com) ([itch.io](https://quaternius.itch.io/universal-animation-library)) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) (public domain dedication; no attribution required) |

`clips.bin` is made by `tools/human/pack_clips.py` from the libraries' glTF clips: each bone's turn from the rest
pose in the parent's frame, 6 bytes a key at 30 frames a second, the pelvis' place in leg lengths, loop flags, ground
speed and the frames each foot is on the ground.
