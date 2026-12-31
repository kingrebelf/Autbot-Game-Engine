# Sound

Autbot's world makes its own sound. Nothing is recorded: wind, leaves, water, birds, insects, footsteps, axe
blows, falling trees, vehicle engines and the music are all synthesised from what is happening, the same way the
trees and terrain are generated. Games can add their own `.wav` files on top (sounds, dialogue, music stems).

Every sound placed in the world is a 3D voice: it fades with distance, is panned to where it is, shifts in pitch
when it moves (Doppler), loses its highs over distance and behind hills and walls, comes through open doors, and is
reverberated by the space the listener is in. Six mixing buses carry it, with sidechain ducking so dialogue is
always heard. An agent cannot listen, so every part of this can be checked with numbers (`audio_state`).

![Engine sound synthesised from rpm: a V8 against an inline-4](images/audio/engine_rpm_sweep.png)

## What you hear

| Sound | Follows |
| --- | --- |
| Wind | the `wind` setting, in gusts that travel past; stronger the higher you are, sheltered among trees; also your own speed (an open car, a fall); none where there is no air (Selene) |
| Leaves and needles | the trees around you and the wind; needles rush, leaves rustle |
| Rain | the `rain` setting and what it falls on: spatter on paving, a soft hiss on soil, taps on leaves, a drumming roof when you are under one, and dull and far off from indoors |
| Snow | is silent, and hushes everything else |
| Thunder | lightning in a storm: each stroke has a distance (hundreds of metres to 12 km), the clap comes at the speed of sound and is a crack when near, a long rumble when far |
| Sea, lakes, rivers | waves breaking on a coast, lapping by still water, running water and waterfalls by streams |
| Birds | ten kinds with their own songs; from first light, loudest around sunrise; fewer in wind, rain and cold; owls and nightingales at night in woods; gulls by the sea |
| Insects and frogs | crickets on warm nights (they chirp faster the warmer it is, as real ones do), cicadas in hot woods by day, frogs in wetlands at night |
| A town | far-off traffic when there are buildings around |
| Indoors | walls and a roof around you (or an indoor acoustic zone) shut the outside out |
| Footsteps | the ground under you and your shoes (see below); faster when running; characters near you too |
| Landing | a thud when you land hard |
| Trees | being cut, starting to fall and hitting the ground (placed where the tree is) |
| Splashes | going into the water or under it |
| Combat | shots by kind of gun, empty and reload clicks, explosions, hits on what was hit |
| Collisions | vehicle crashes by how hard they are, breaking glass, broken parts, bodies falling |
| Doors | opening and closing, wood or metal; car doors when you get in and out |
| Streets | sirens, horns, crowds, fires, street music, fireworks and building work, from the city's events |
| Vehicles | every vehicle near you has a synthesised engine following its rpm, throttle and gear changes, with tyres on the road or the dirt and a squeal when they slip |
| Menus | clicks when you move and choose; the world is hushed while a menu is up |
| Missions | short musical phrases for started, completed, failed and found out |
| Music | only when a game turns it on (`set_music`) |
| Under water | everything is muffled, with an underwater reverb |

![Weather, water and wildlife](images/audio/nature.png)

## Sound effects

`play_sound {sound}` takes these names besides `footstep`, `tone` and `.wav` files:

| Group | Names |
| --- | --- |
| Combat | `gunshot` (with `weapon`: `pistol`, `smg`, `rifle`, `shotgun`, `sniper`, `suppressed`), `gun_empty`, `gun_reload`, `explosion` (with `size`), `punch`, `whoosh` |
| Hits | `impact` (with `material`: `metal`, `panel`, `wood`, `stone`, `glass`, `plastic`, `soil`, `flesh`, and `size` 0..1), `glass_break`, `car_crash`, `crash`, `thud`, `chop`, `creak`, `splash` |
| Doors | `door_open`, `door_close`, `door_metal`, `car_door` |
| Streets | `siren`, `siren_yelp`, `siren_two_tone`, `horn`, `alarm`, `crowd`, `cheer`, `applause`, `fire`, `firework` |
| Sky | `thunder` |
| Interface | `ui_click`, `ui_hover`, `ui_back`, `ui_open`, `ui_confirm`, `ui_error`, `ui_notify`, `pickup`, `cash` |

Sirens, horns, alarms, crowds and fires go on for `seconds`, or with `loop: true` until `stop_sounds {id}`. Each
name has its own natural reach: a shot carries kilometres, a door some tens of metres. Every playing of a sound is
a little different.

Impacts are modelled as the struck thing ringing: a few modes with the spacing and damping of the material, struck
by a pulse that is shorter, and so brighter, the harder the blow. Shots and blasts are a pressure wave (sharp
front, long shallow dip), the hiss of the gas, the action of the gun and the ground's reflection.

![Gameplay sounds](images/audio/effects.png)

**From events.** Nothing needs wiring up: the engine listens to its own events (`weapon_fired`, `explosion`,
`vehicle_collision`, `entity_hit`, `door_opened`, `mission_completed`...). A script can raise its own:
`emit("gunshot", "120,-40")` (x and z as text), and the same for `explosion`, `car_crash`, `horn` and `glass`, are
heard there.

## Footsteps: 15 surfaces, 5 shoes

`play_sound {sound: "footstep", surface, shoe}`. Surfaces: `grass`, `dirt`, `gravel`, `rock`, `concrete`,
`asphalt`, `tile`, `wood`, `metal`, `carpet`, `sand`, `snow`, `mud`, `water`, `leaves`. Shoes: `barefoot`,
`sneaker`, `boot`, `heel`, `dress_shoe`.

A step is two strikes (heel, then the ball of the foot). The shoe sets how hard and bright the strike is, the gap
between heel and toe and how heavy it lands; the surface sets the body noise, the texture (gravel crunch, snow
squeak, leaf crackle, sand hiss), resonances (wooden boards, metal plate, tiles) and wetness (mud, water).

![Footsteps on 15 surfaces and with 5 shoes](images/audio/footsteps.png)

**The player's steps** follow the ground: snow (also where fallen snow lies, on streets once it is thick), sand, mud in marshes and
swamps, gravel on scree, rock on steep slopes and bare mountains, dry leaves in dense deciduous woods (and any dense
wood in autumn), grass, dirt; water when wading. Standing on an entity (a floor, a deck, a bridge) uses that
entity's `data.surface`, or a surface from its `material` (stone is concrete, iron and steel are metal, oak and
pine are wood...). `set_footsteps {shoe, surface}` changes the player's shoe or overrides the surface (`auto`
follows the ground again). Console: `shoe boot`.

**Other characters** play footsteps with `play_sound {sound: "footstep", entity: id}`: the step is placed at the
entity, its shoe comes from the entity's `data.shoe`, its surface from the ground under it unless given.

**Timed to animation:** `set_anim_sounds {id | clip, markers: [{time, sound, surface?, shoe?, volume?}]}` puts
sound markers on a clip. When the clip being played crosses a marker's time (also across the loop), the sound plays
at the entity. With `clip`, every entity playing that clip uses the markers (unless it has its own, by `id`). For a
walk cycle, put a `footstep` marker at each foot contact:

    set_anim_sounds {clip: "Walk", markers: [{time: 0.05, sound: "footstep"}, {time: 0.55, sound: "footstep"}]}

An empty `markers` list removes them.

## 3D sound

`play_sound {sound, position}` or `{sound, entity}` starts a placed voice; the engine updates it every frame:

- **Distance:** full volume up to `min_distance` (default 4 m; footsteps 1.5 m), then inverse distance scaled by
  `rolloff` (1 = inverse distance), fading smoothly to nothing at `max_distance` (default 400 m; footsteps 50 m).
- **Direction:** equal-power panning relative to where the player faces; sounds behind are a little quieter and
  duller.
- **Doppler:** from the relative velocity of the listener and the source (entity velocity, vehicle velocity, or how
  fast the position changes): rate = (343 + v_listener) / (343 + v_source), along the line between them, clamped to
  0.5..2 and smoothed. The voice is read at that fractional rate, so a passing car drops in pitch.
- **Air absorption:** high frequencies fade with distance (low-pass at 20 kHz / (1 + d / 28 m), at least 250 Hz):
  about 4.4 kHz at 100 m, 550 Hz at a kilometre, which is close to what air does on a mild day.
- **The speed of sound:** a one-shot sound 340 m away is heard a second after it happens.
- **Headphones:** with the `headphones` setting on, the far ear hears a sound up to 0.7 ms later and with its highs
  shaded by the head (a sphere model), instead of only quieter. Leave it off for loudspeakers.
- **Occlusion:** the line from the listener to the source is checked about 7 times a second against the terrain
  (14 samples along it) and against walls: entities with `collider` that are at least 1 m across and tall (rotated
  boxes; trees and `data.occlude: false` do not block). A hill or wall in the way lowers the level and the highs
  (one wall: about -5 dB and a low-pass near 2 kHz; behind a hill: down to about 600 Hz).
- **Reverb send:** the further a sound is, the more of it goes to the reverb.
- A looping sound on an entity stops when the entity is deleted.

![A V8 passing at 30 m/s](images/audio/doppler_flyby.png)

## Rooms, doors and reverb

An acoustic zone is a box or sphere with its own reverb and doors:

    define_acoustic_zone {name: "hall", preset: "hall", box: {min: [0, 40, 0], max: [20, 48, 30]},
                          portals: [{name: "front", position: [10, 41, 30], open: true}]}
    set_portal {zone: "hall", portal: "front", open: false}
    list_acoustic_zones
    remove_acoustic_zone {name: "hall"}          (or "*" for all)

- **Reverb follows the listener.** Inside a zone the reverb glides to the zone's (and fades in over the zone's
  `blend` metres at its edge, default 1.5). Outside every zone the reverb comes from the surroundings: `forest`
  among trees, `street_canyon` among four or more tall buildings within 45 m, `underwater` with the head under
  water, otherwise `outdoor_open`.
- **Presets:** `outdoor_open`, `forest`, `street_canyon`, `small_room`, `bathroom`, `hall`, `cathedral`, `cave`,
  `tunnel`, `garage`, `car_interior`, `underwater`. `params: {decay, size, damping, wet, predelay}` overrides any
  field (decay is RT60 in seconds, size 0.2..2, damping 0..1, wet 0..1, predelay in seconds). Nested zones work:
  the smallest zone containing a point wins.
- **Sound through doors.** A source in another zone than the listener is heard through the nearest open door on the
  way (out of the source's zone, into the listener's): it seems to come from the door, at the length of the path
  through it, about 4 dB quieter and duller per door. With every door closed it is heard through the walls: about
  -14 dB and below 450 Hz. `audio_state.placed[].via` names the doors a sound came through and `muffled` says when
  it came through walls.
- Zones are saved with scenes (the `acoustics` section).

![Reverb tails of the presets](images/audio/reverb_tails.png)

The reverb is a stereo Freeverb-style network (eight damped feedback combs and four all-passes per channel, with a
pre-delay) on a send bus; its feedback is set from the decay time and its parameters glide (about 0.8 s) so moving
between spaces crossfades instead of switching.

## Mixing buses

Six buses: `ambience`, `effects`, `music`, `ui`, `dialogue`, `vehicles`, plus the `reverb` return. Each has the
player's volume setting (`volume_<bus>`, kept with the quality choices) times the game's mix volume:

    set_mix {bus: "music", volume: 0.5}               the game's level for a bus (0..2)
    set_mix {bus: "ambience", mute: true}
    set_mix {bus: "dialogue", solo: true}             hear only soloed buses
    set_mix {bus: "effects", lowpass: 800}            muffle a bus (a stun, a dream sequence)
    set_mix {bus: "dialogue", duck: {music: 12, ambience: 6}}    the ducking matrix, in dB
    set_mix {attack: 0.1, release: 0.8, max_dialogue: 2}
    set_mix {reset: true}
    get_mix

**Ducking** is a sidechain matrix: while a bus has voices playing, it takes its dB off the buses it ducks, with a
smooth attack and release. By default dialogue ducks music by 9 dB, ambience by 6, effects by 4 and vehicles by 5.
Any bus can duck any other (an explosion on effects ducking the music, say). `audio_state.buses.<bus>.ducked_db`
shows how far each bus is ducked now.

![Music ducking under a line of dialogue](images/audio/ducking.png)

## Dialogue

    play_dialogue {path: "voice/guard_01.wav", speaker: "guard", priority: 6, entity: 42}
    play_dialogue {sound: "babble", seconds: 3, speaker: "narrator", priority: 8}

Each line has a speaker and a priority (0..10). One speaker says one line at a time, and at most `max_dialogue`
(default 2) lines play at once. When a line cannot play at once, its `policy` decides:

| Policy | It outranks the line in the way (or is the same speaker at the same priority) | It does not |
| --- | --- | --- |
| `interrupt` (default) | that line is cut (a 40 ms fade, status `interrupted`) and this one plays | it waits in the queue |
| `queue` | it waits in the queue | it waits in the queue |
| `drop` | that line is cut and this one plays | it is dropped (status `dropped`) |

Waiting lines start as soon as they can, highest priority first (at most 16 wait). `position` or `entity` places
the voice in the world (it is still on the dialogue bus); without them it is a narrator in your head. `babble` is a
synthesised stand-in voice (vowel formants in syllables) for testing without recordings. `audio_state.dialogue`
lists the lines with their status (`pending`, `queued`, `playing`, `finished`, `interrupted`, `dropped`,
`stopped`); `stop_sounds {id}` stops one.

**Rust API** (for the cinematic director and games, in `src/audio.rs`):

```rust
pub enum DialogueSource { Buffer(Arc<Vec<f32>>) /* mono 48 kHz */, Wav(String) }
pub struct DialogueRequest { pub source: DialogueSource, pub speaker: String, pub priority: u8,
    pub position: Option<[f64; 3]>, pub entity: Option<u32>, pub policy: Policy, pub volume: f32 }
impl DialogueRequest {
    pub fn buffer(samples: Arc<Vec<f32>>, speaker: &str, priority: u8) -> Self;
    pub fn wav(path: &str, speaker: &str, priority: u8) -> Self;
}
pub fn play_dialogue(e: &mut Engine, req: DialogueRequest) -> Result<u64, String>;   // a handle
pub fn dialogue_playing(e: &Engine, handle: u64) -> bool;          // pending, queued or playing
pub fn dialogue_status(e: &Engine, handle: u64) -> Option<&'static str>;
pub fn stop_dialogue(e: &mut Engine, handle: u64);
pub fn babble(seconds: f32, seed: u32, pitch_hz: f32) -> Vec<f32>;   // a stand-in voice
```

`Policy` is `crate::audio_dsp::Policy::{Interrupt, Queue, Drop}`. With sound off (`--no-audio`, unit tests) a line
still "plays" silently for its length on the simulation clock, so sequencing code behaves the same.

## Adaptive music

Off until a game turns it on, so the default world has no music.

    set_music {state: "explore", intensity: 0.3}
    set_music {state: "combat", intensity: 0.9}       lands on the next bar line
    set_music {intensity: 1}                          layers fade in and out smoothly
    set_music {key: "D", tempo: 120, volume: 0.8}     tempo 0 = the state's own
    set_music {stems: {percussion: "music/drums.wav"}}    a looping stem replaces a layer ("" removes it)
    set_music {state: "off"}
    music_stinger {name: "success"}                   hit, success, fail, discover, danger: on the next beat
    music_state

The score is procedural and in a key: each state has a mode, a four-bar chord progression (one chord a bar), a
tempo and its grooves. Layers come in with intensity: a pad (the chord over its root) always, bass from 0.2,
percussion (kick, snare, hats) from 0.45 and an arpeggio from 0.7, each scaled by the state. The pad's voices move
to the nearest notes of the next chord, the bass walks into chord changes, and the drums fill at the end of every
fourth bar.

| State | Mode, progression | Tempo |
| --- | --- | --- |
| `explore` | major, I V vi IV | 96 |
| `tension` | minor, i VI III VII | 84 |
| `combat` | minor, i VI VII i | 140 |
| `chase` | minor, i VII VI VII | 160 |
| `stealth` | minor, i iv i v (sparse, low) | 88 |
| `victory` | major, I IV V I | 120 |
| `calm` | major, I vi IV V | 70 |
| `mission_fail` | minor, i iv VI v | 66 |

State, tempo and key changes wait for the next bar line, so transitions are in time; stingers wait for the next
beat. Stems loop from the bar where the state changed. The `music` bus volume (`volume_music`) applies on top.
Console: `music combat 0.8`, `music off`, `music`.

![Music layers coming in with intensity](images/audio/music_intensity.png)

## Vehicle engines

Every vehicle within about 370 m of the listener has an engine voice on the `vehicles` bus, placed on the car and
fed its rpm, throttle and gear changes from the soft-body drivetrain each frame (so Doppler applies when it passes).

- A four-stroke engine fires `cylinders` times every two revolutions: its fundamental is `rpm * cylinders / 120`
  Hz. Each firing is a pressure pulse, sharper under load and at revs, through exhaust and intake resonances; the
  per-cylinder pulse pattern gives each layout its character (the cross-plane V8's burble, the flat-six's rasp,
  the V12's smooth wail). The pulses travel down an exhaust pipe with reflections at its open end, and at low revs
  the valve gear and the intake are heard on top.
- Tyres: a roar that grows with speed, on tarmac or on loose ground, and a squeal when they slip on hard ground.
- Profiles: `inline4` (turbo), `v6`, `v8`, `flat6` (turbo), `v12`, `electric` (a motor whine at rpm/60 x 8 with
  inverter tones). The profile is guessed from the vehicle's name (an inline-4 when nothing matches);
  `vehicle_sound {id, profile}` sets it.
- Lifting off at revs gives crackles and pops; turbo engines whistle as they spool and dump through the blow-off
  valve when you lift; a gear change dips the sound briefly.

```
vehicle_sound {id: 1, profile: "v8"}                   choose a car's engine
vehicle_sound {id: 1, rpm: 4000, throttle: 1}          hold its rpm and throttle; {id: 1, auto: true} gives them back
vehicle_sound {profile: "flat6", rpm: 5000, throttle: 0.8}    a test engine 6 m in front of you
vehicle_sound {profile: "off"}                         stop the test engine
```

**Rust API:** `set_engine_sound(e, key, position, velocity, rpm, load, profile) -> Result<u64, String>` runs an
engine for any `key` you own (call it every frame; it stops a second after the last call), and
`stop_engine_sound(e, key)`.

## Volume

The menu's settings and the console:

    volume 0.6          master volume, 0-1 (mute toggles it)
    set volume_ambience 0.5
    set volume_effects 1
    set volume_music 0.7
    set volume_ui 0.6
    set volume_dialogue 1
    set volume_vehicles 0.9
    mix                 every bus: setting x game mix, and its level
    mix music 0.5       the game's mix volume for a bus; mix ui mute | unmute | solo | unsolo
    music [state|off] [intensity]
    shoe <barefoot|sneaker|boot|heel|dress_shoe>
    sound chop          play a sound to try it; sound footstep gravel boot
    audio               device, voices, level, reverb and surface

The volumes are display settings: they are saved with your quality choices, not in scenes or save games. The game's
mix (`set_mix`) and music state are not saved; acoustic zones are saved with scenes. `--no-audio` starts the engine
without sound.

## Games and agents

| Tool | What it does |
| --- | --- |
| `play_sound {sound, position? \| entity?, volume?, pitch?, pan?, bus?, surface?, shoe?, weapon?, material?, size?, loop?, min_distance?, max_distance?, rolloff?, freq?, seconds?}` | any of the [sound effects](#sound-effects), `footstep`, `tone`, or a `.wav` file (cached); returns its `id` |
| `stop_sounds {id?}` | stop one sound (any id, dialogue too), or every effect and dialogue line |
| `audio_state` | everything below, in numbers |
| `record_audio {path, seconds}` | record the mix to a `.wav`; event `audio_recorded {path, seconds, peak, rms}` |
| `set_footsteps {shoe?, surface?}` | the player's shoe; a surface override (`auto` follows the ground) |
| `set_anim_sounds {id \| clip, markers}` | sounds at animation clip times (foot contacts...) |
| `define_acoustic_zone {name, preset \| params, box \| center + radius, portals?, blend?}` | a room, hall, cave... with doors |
| `set_portal {zone, portal?, open}` | open or close a door |
| `list_acoustic_zones`, `remove_acoustic_zone {name}` | the zones, and the one the listener is in |
| `set_mix {bus?, volume?, mute?, solo?, lowpass?, duck?, attack?, release?, max_dialogue?, reset?}`, `get_mix` | the mix |
| `play_dialogue {sound \| path, speaker, priority?, position? \| entity?, policy?, volume?, seconds?}` | a line of dialogue |
| `set_music {state?, intensity?, stems?, tempo?, key?, volume?}`, `music_stinger {name}`, `music_state` | adaptive music |
| `vehicle_sound {id?, profile?, rpm?, throttle?, shift?, auto?, position?, volume?}` | engine sounds |

Scripts: `play_sound(name)` and `play_sound_at(name, x, y, z)`.

## Checking sound without ears

`audio_state` returns:

- `master`, and per bus in `buses`: `peak`, `rms` (the last 20 ms or so), `volume` (setting), `mix_volume`,
  `mute`, `solo`, `lowpass`, `ducks` (its row of the ducking matrix) and `ducked_db` (how much it is ducked now);
  `buses.reverb` is the reverb return.
- `playing`: the names of the voices (`footstep:gravel:boot`, `chop`, `engine:v8`, `dialogue:guard`...).
- `placed`: the nearest placed voices with `distance`, `gain`, `pan`, `doppler` (the playback rate), `lowpass`,
  `occluded`, `via` (doors), `muffled` and `speed`.
- `listener`: `biome`, `surface`, `shoe`, `standing_on` (an entity id), `zone`, `outdoor` preset, `speed`.
- `reverb`: the preset and the parameters heard now (they glide).
- `dialogue`: `active`, `queued` and recent `lines` with their status.
- `music`: `on`, `state` and `playing_state` (they differ until the bar line), `bar`, `beat`, `layers` (each
  layer's level), `key`, `mode`, `tempo`, `level`.
- `engines`: the engine voices and their profiles.
- `ambience`: the levels the world drives (wind, forest, water, birds, insects, under water).

Examples: after chopping a tree, `playing` lists `chop` and `buses.effects.rms` is above 0. A car driving past
shows a `doppler` above 1 while it approaches and below 1 as it leaves. Behind a hill, `placed[].occluded` is true
and its `lowpass` is a few hundred Hz. With a line of dialogue playing, `buses.music.ducked_db` is near 9. After
`set_music {state: "combat"}` the `music.playing_state` changes at the next bar. In a quiet meadow at night,
`ambience.birds` is near 0 and `insects` above 0. `record_audio` keeps a file a person can listen to later.

`limiter_db` is how much the final limiter holds the mix down now (0 almost always; steady values above 3 or so
mean the mix is too hot), and `mixer_load` the part of real time the mixer needs. `ambience` also has rain, surf,
stream, frogs, cicadas, town, `roof`, `indoors` and the temperature the crickets go by.

A headless engine has no speakers but still mixes the sound in real time, so meters and recordings work in the
cloud and in CI.

## How it works

| File | What it does |
| --- | --- |
| `src/audio_dsp.rs` | the mixer, on its own thread: voices with a fractional-rate reader (Doppler) and a smoothed gain, equal-power pan, low-pass and reverb send per voice; the ambience; buses with mute, solo, low-pass and the ducking matrix; dialogue priorities and the queue; the reverb send; meters. The engine talks to it only through commands and hears back through events. |
| `src/audio.rs` | the world heard: surroundings a few times a second, every placed voice each frame, footsteps, events, vehicles, animation markers; the tools, console commands and the Rust API |
| `src/audio_spatial.rs` | distance, pan, Doppler, air absorption, occlusion (terrain and boxes), acoustic zones, doors and the outdoor reverb choice (pure geometry, unit-tested) |
| `src/audio_reverb.rs` | the reverb and its 12 presets |
| `src/audio_music.rs` | the adaptive score |
| `src/audio_engine_synth.rs` | engine synthesis |
| `src/audio_foley.rs` | footsteps |
| `src/audio_fx.rs` | shots, blasts, thunder, impacts, glass, doors, sirens, crowds, fire, interface sounds |
| `src/audio_nature.rs` | the ambience: wind, rain, water, birds, insects, frogs, a town |
| `src/audio_prim.rs` | the parts they share: noise, filters, struck modes, band-limited waves |
| `src/audio_world.rs` | which of them play when: surroundings, wildlife hours, and the engine's events |

The mixer runs fed by the sound device (cpal: WASAPI on Windows, Core Audio on macOS, ALSA on Linux) or, without
one, by a timer. It never allocates or frees while it renders:
voices are built on the engine's thread and handed over, and handed back when they end.

At most 96 voices play at once. When one more is wanted, the voice that can be heard least (its level after
distance, and its priority) fades out in 5 ms; dialogue never gives way, and interface sounds and loops only last. The master ends
in a look-ahead limiter at -1 dBFS (3 ms ahead), so two dozen explosions at once are loud, not distorted.

A worst case of 96 moving voices with filters and reverb sends, 16 of them engines, the cathedral reverb, combat
music at full intensity and wind, leaves, water, birds and insects takes about 18% of real time on one core in a
release build (measured on a shared cloud machine; a normal scene takes a few percent).

The same five things rendered by the first version of the sound and by this one: birds, an idling V8, 24 crashes at
once, a line of dialogue and a whisper (left before, right after; low notes at the bottom, on a logarithmic scale):

![Before and after](images/audio/before_after.png)

### Levels

Nobody has tuned these by ear: they are set from measurements, with real sounds' levels as a guide. At full volume
in LUFS (short, loud events as their loudest 0.4 s): a breeze about -35, a gale -17, steady rain -25, birds -30,
crickets -37, footsteps -18 (gravel) to -32 (carpet), an idling V8 -33 and the same at full throttle -15, music -17
to -23, speech -14 to -18, a rifle shot -12, an explosion near by -5.

The figures on this page are rendered from the engine's own synthesis by `cargo test audio_figures -- --ignored`
(`src/audio_figures.rs`), which writes them to `docs/images/audio/`.

Limits: occlusion uses boxes (an entity's scale and rotation) and terrain samples, not meshes; doors connect a zone
to whatever is outside it (and nested zones); the reverb is one shared space (the listener's), not one per source;
engine profiles are guessed from a vehicle's name, as BeamNG data does not say how many cylinders an engine has.
