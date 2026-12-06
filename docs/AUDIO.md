# Sound

Autbot's world makes its own sound. Nothing is recorded: wind, leaves, water, birds, insects, footsteps, axe
blows and falling trees are all synthesised from what is happening, the same way the trees and terrain are
generated. Games can add their own `.wav` files on top.

## What you hear

| Sound | Follows |
| --- | --- |
| Wind | the `wind` setting, gusting; stronger the higher you are; none where there is no air (Selene) |
| Leaves rustling | trees around you and the wind |
| Water lapping | open water within about 30 m, or standing in it |
| Birdsong | trees and daylight, loudest at dawn; quiet high up and under water |
| Insects | warm nights (not on snow) |
| Footsteps | the ground under you: grass, dirt, rock (also on steep slopes), sand, snow, or water when wading; faster when running |
| Landing | a thud when you land hard |
| Chopping, creaking, crashing | trees being cut, starting to fall and hitting the ground (placed where the tree is) |
| Splashes | going into the water or under it |
| Under water | everything is muffled |
| Saving | a short tone (interface sounds) |

Sounds that happen somewhere else are panned left or right and fade with distance (nothing past 400 m).

## Volume

The menu's settings and the console:

    volume 0.6          master volume, 0-1 (mute toggles it)
    set volume_ambience 0.5
    set volume_effects 1
    set volume_music 0.7
    set volume_ui 0.6
    sound chop          play a sound to try it
    audio               device, voices and level

The volumes are display settings: they are saved with your quality choices, not in scenes or save games.
`--no-audio` starts the engine without sound.

## Games and agents

| Tool | What it does |
| --- | --- |
| `play_sound {sound, position?, volume?, pitch?, pan?, bus?, surface?, freq?, seconds?}` | `footstep`, `thud`, `chop`, `creak`, `crash`, `splash`, `tone`, or a `.wav` file (cached) |
| `audio_state` | output device, level meters (peak and RMS) per bus and for the mix, what is playing, the ambience levels and the ground surface |
| `record_audio {path, seconds}` | record the mix to a `.wav`; event `audio_recorded {path, seconds, peak, rms}` |
| `stop_sounds` | stop every effect |

Scripts: `play_sound(name)` and `play_sound_at(name, x, y, z)`.

An agent cannot listen, so it checks sound with numbers: after chopping a tree, `audio_state` should list `chop` and
the effects bus should show a level; in a quiet meadow at night, `ambience.birds` should be near 0 and `insects` above
0. `record_audio` keeps a file a person can listen to later.

A headless engine has no speakers but still mixes the sound in real time, so meters and recordings work in the
cloud and in CI. Buses: `ambience`, `effects`, `music`, `ui`.

## How it works

`src/audio_dsp.rs` is the mixer: noise generators, one-pole and band-pass filters, envelopes, a voice per sound
(at most 96) and the ambience generator, mixed per bus with a soft limiter. It runs on its own thread, fed by the
sound device (cpal: WASAPI on Windows, Core Audio on macOS, ALSA on Linux) or, without one, by a timer.
`src/audio.rs` turns the world into mixer commands every frame: the biome, forest and water around the player a few
times a second, footsteps from the player's speed and ground, and the engine's own events (`tree_felled`,
`tree_landed`, `entered_water`...).
