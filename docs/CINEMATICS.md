# Cinematics and voice

Cutscenes are sequences on a timeline: cameras with real lenses, a cut track that chooses between them,
actors that move, animate, look at each other and speak, dialogue with subtitles and lip sync, lights,
weather and time of day, music cues, sounds and script events. A voice director turns each line of dialogue
into timed words and phonemes, mouth shapes (visemes) and audio, from a voice profile and a direction such as
"angry, 0.8, stress *every*".

Everything is plain JSON (`cinematics/<name>.json`, `voices/<name>.json`) and every part can be checked
without watching or listening: `cutscene_state` reports exactly what is on screen, `dialogue_preview` the
timing, pitch and levels of a line.

![The demo cutscene's timeline: cuts, three cameras, actors with lip sync, dialogue, the lamp's light, music and markers](images/cinematic/timeline.png)

Contents: [Quick start](#quick-start) · [The sequence format](#the-sequence-format) · [Playback](#playback) ·
[The voice director](#the-voice-director) · [Tools](#tools) · [Worked example](#worked-example) ·
[Checking without eyes or ears](#checking-without-eyes-or-ears) · [Limits](#limits-and-honest-status)

## Quick start

The demo, a short scene at a lighthouse between Ruth (72) and her great-niece June, is in
`cinematics/lighthouse.json` with its voices in `voices/`. It spawns its own characters (two coloured
cylinders) and lamp next to the site's spawn point:

    autbot call cutscene_play '{"name": "lighthouse"}'
    autbot call cutscene_state '{}'

Or in the console: `cutscene play lighthouse`. Esc, Enter or pad east (B / Circle) skips it.

From a shot list in one call:

    create_cutscene {name: "talk", shots: [
      {framing: "establishing", subject: "Ruth", other: "June"},
      {framing: "over_shoulder", subject: "Ruth", other: "June", line: {speaker: "Ruth", text: "Fetch the kettle."}},
      {framing: "close_up", subject: "June", other: "Ruth", line: {speaker: "June", text: "Now?", emotion: "surprised"}},
      {framing: "two_shot", subject: "Ruth", other: "June", transition: "dissolve"}]}

Each shot gets a camera placed from where the characters stand, a cut, and its line, timed by the voice
director; the shot lasts as long as the line needs. The framing keeps a camera operator's habits:

- the distance follows from the lens and how much of the subject the framing shows (a close-up is the head and
  shoulders, a medium shot from the waist up, a wide shot the whole figure), at any height of character;
- eyes sit on the upper third with a little headroom, and there is more room in front of a face than behind it;
- faces are seen three quarters on, clear of whoever stands opposite;
- every shot of two people stays on one side of the line between them, so they keep facing each other across cuts;
- a wall or the ground in the way brings the camera in front of it, on a wider lens;
- shots push in slowly and most are held in the hand a little (see `handheld`).

## The sequence format

    {
      "name": "lighthouse", "duration": 29.4, "fps": 24,
      "letterbox": 2.39,            // aspect ratio of the bars, 0 = none
      "subtitles": true,
      "ground_anchor": [0, 0],      // optional: camera and sound y are heights above the ground at [x, z]
      "cameras": [...], "cuts": [...], "actors": [...], "dialogue": [...],
      "lights": [...], "environment": [...], "music": [...], "sfx": [...], "events": [...], "markers": [...]
    }

Times `t` are seconds from the start. Positions are the site frame (x east, z south, y up, metres). Keys may be
given in any order; they are kept sorted.

### Cameras and cuts

    {"name": "on_ruth", "ease": "catmull_rom",
     "keys": [{"t": 0, "position": [3, 1.6, 1.35], "look_at": [0, 1.45, 0],
               "focal_mm": 50, "sensor_mm": 36, "aperture": 2.8, "focus_distance": 0, "roll": 0}],
     "follow": {"entity": "June", "offset": [0, 0, 0]},          // optional: positions are offsets from June
     "look_at_entity": {"entity": "Ruth", "offset": [0, 0.7, 0]}, // optional: aim at Ruth's head
     "handheld": 0.3}                                             // optional: 0 = locked off

- Aim with `look_at` (a point), or with `yaw` / `pitch` (degrees; yaw 0 faces north, 90 east). `roll` turns
  the picture (degrees, clockwise).
- `ease` joins keys: `catmull_rom` (the default: a smooth spline through every key, with velocities matched
  across keys), `ease_in_out`, `linear`, or `step`. A key's own `ease` overrides it for the segment after it. Two
  equal keys hold the camera still between them, and a spline next to an eased or linear segment meets its speed.
- `handheld` adds an operator's sway, small corrections and tremor: 0.3 is a steady operator, 1 is running. It is
  the same on every playback, and gentler on long lenses.
- The lens: horizontal field of view = 2·atan(sensor / 2·focal), so 50 mm on a 36 mm sensor is 39.6°; the
  renderer's vertical field of view follows from the window's aspect. `aperture` (f-stop) and
  `focus_distance` (metres, 0 = the distance to what the camera looks at, followed as either moves) give the depth of field, reported as
  near and far limits in `cutscene_state` (circle of confusion 0.03 mm).
- The cut track: `{"t": 4.5, "camera": "on_ruth", "transition": "cut" | "dissolve" | "fade_to_black" | "whip",
  "duration": 0.8}`. A cut at exactly `t` is in force at `t`. A fade to black is centred on the cut (dark at the
  cut); a dissolve and a whip run after it. Without cuts, the first camera is used.

### Actors

    {"entity": "June",                 // an entity id or name
     "speaker": "June",                // lip sync of lines by this speaker goes to this actor
     "spawn": {"mesh": "cylinder", "position": [3.6, 0.85, 2.2], "scale": [0.45, 1.7, 0.45],
               "color": [0.22, 0.45, 0.68], "snap_to_ground": true},   // made at play time if missing
     "transform":   [{"t": 0, "position": [3.6, 0.85, 2.2], "rotation": [235, 0, 0]}],
     "animations":  [{"t": 0, "clip": "walk", "speed": 1, "once": false, "blend": 0.25}],
     "look_at":     [{"t": 0, "entity": "Ruth", "weight": 1}],         // or "point": [x, y, z]
     "expressions": [{"t": 1.2, "weights": {"smile": 0.6, "blink": 0}}],
     "visemes":     [{"line": "l1", "start": 2.6, "fps": 30, "frames": [[...15 weights...], ...]}]}

Transform positions are written to the entity as they are (with `snap_to_ground` the y is the height above
the ground). An actor with a look-at target and no rotation keys turns towards it by the weight. Clips are
played as with `play_animation` (the engine blends over 0.25 s; `blend` is kept for when it can do more).

The engine has no morph targets yet, so expression and viseme weights are not shown on a face. They are
evaluated every frame and reported per actor in `cutscene_state`, raised with each line as a `cutscene_line`
event (with the actor's entity), and available to Rust code as `cinematic::facial_weights(engine, entity)` for a
facial rig to bind. The 15 visemes are `sil PP FF TH DD kk CH SS nn RR aa E ih oh ou`.

### Dialogue

    {"id": "l4", "speaker": "Ruth", "voice": "Ruth", "text": "Then we light the lamp early...",
     "take": 0, "start": 14.8,
     "direction": {"emotion": "stern", "intensity": 0.7, "emphasis": ["every"],
                   "pauses": [{"after_word": 4, "seconds": 0.25}], "breaths": [0]},
     "audio": "",                       // a recorded take (.wav) instead of the built-in voice
     "position": [0, 1.5, 0],           // optional: where the voice comes from (default: the actor)
     "duration": 5.6, "words": [{"word": "Then", "start": 0.38, "end": 0.55}, ...]}   // written by the director

`duration` and `words` are worked out by the voice director whenever a line changes; subtitles are timed from
the words: at most two lines of 42 characters, with the speaker's name, each part on screen until the next
begins.

### Lights, environment, music, sound, events, markers

    "lights":      [{"entity": "lamp", "keys": [{"t": 16, "color": "#ffc070", "brightness": 6, "range": 30}]}]
    "environment": [{"t": 0, "values": {"time_of_day": 19.0, "wind": 0.3, "cloud_cover": 0.5}, "weather": "storm"}]
    "music":       [{"t": 0, "action": "cue", "cue": "tension", "intensity": 0.35, "fade": 2},
                    {"t": 14.8, "action": "intensity", "intensity": 0.9, "fade": 3}, {"t": 29, "action": "stop"}]
    "sfx":         [{"t": 16.1, "sound": "creak", "position": [-1.2, 2.6, -1], "volume": 0.8}]
    "events":      [{"t": 16, "kind": "emit", "name": "lamp_lit", "data": "lighthouse"},
                    {"t": 20, "kind": "command", "name": "time 19.5"}]
    "markers":     [{"t": 14.8, "name": "decision"}]

Light keys set the entity's light (it gets one if it has none). Environment values (`time_of_day`,
`fog_density`, `cloud_cover`, `rain`, `snow`, `wind`) ease between keys; `weather` presets apply when reached.
A music cue drives the adaptive score ([AUDIO.md](AUDIO.md)): a state name (`explore`, `tension`, `combat`, `chase`,
`stealth`, `victory`, `calm`, `mission_fail`) starts or changes it on the next bar line at the key's intensity,
`intensity` keys bring layers in and out, `stop` ends it. A `.wav` path plays on the music bus. Any other cue is
only raised as a `cutscene_music` event for the game to act on. `emit` events reach scripts and agents as `script_event`
and `cutscene_event`; `command` runs a console command.

## Playback

- `cutscene_play {name, from?, rate?, loop?, timeline?}` takes the camera: the renderer draws from the
  cutscene's camera and the player's movement input is ignored; when the cutscene ends the camera is the
  player's again exactly as it was (the player was never moved). `rate` slows down, speeds up or reverses.
- `cutscene_pause`, `cutscene_seek {t}` (scrub) or `{frames: 1}` (step one frame at the sequence's fps),
  `cutscene_stop {restore?}`. With `restore: true` actors, lights and settings go back to how they were.
- Skipping: Esc, or the action `skip_cutscene` (Enter, pad east); the scene jumps to its end state. Esc does not
  open the menu while a cutscene runs.
- Overlays go through the game UI (widget ids `cine.*`), so they are in screenshots: letterbox bars, fades,
  subtitles, and with `timeline: true` an editor strip with every track, its keys, the shots, the dialogue and
  the playhead.
- Events: `cutscene_started`, `cutscene_cut`, `cutscene_line`, `cutscene_music`, `cutscene_event`,
  `cutscene_marker`, `cutscene_skipped`, `cutscene_finished` (with `stopped: true` when stopped early).
- Scripts: `play_cutscene(name)`, `cutscene_playing()`. Console: `cutscene play|stop|pause|skip|list`.
- Scenes: `save_scene` writes the cutscenes in memory under `"cinematics"`; `load_scene` reads them back.

![The overlay drawn by the HUD shader: letterbox, the editor strip and a subtitle](images/cinematic/overlay.png)

## The voice director

### Voice profiles

`voices/<name>.json`, set with `voice_profile_set {name, profile: {...}}`:

| Field | Meaning |
| --- | --- |
| `apparent_age` | Years. With `timbre` sets the pitch when `pitch_base` is 0 (women's voices fall with age, men's fall then rise a little) and the vocal tract size. |
| `timbre` | `feminine`, `masculine` or `neutral`. |
| `pitch_base`, `pitch_range` | Hz (0 = automatic); semitones of movement. |
| `personality`, `notes` | Words, for people and agents writing lines. |
| `texture` | `breathiness`, `roughness` (rasp), `nasality`, 0..1. |
| `pace_wpm` | Words per minute. |
| `emotional_baseline`, `baseline_intensity` | What a "neutral" line leans to (Ruth: `composed`). |
| `stress_response` | How stressed lines (angry, afraid, stern, worried) change the voice: `pace`, `pitch`, `range`, `energy`, `roughness`, and a description. Ruth's is "sharper: clipped, louder, quicker". |
| `relationships` | `{name: description}`. |
| `pronunciations` | `{word: "ARPABET"}`, e.g. `{"shoal": "SH OW1 L"}`; tried before the dictionary and the rules. |

### Direction and takes

`direct_performance {sequence, line, emotion, intensity, emphasis, pauses, breaths, laughter, interruption, pace,
pitch, takes}`. Emotions: neutral, happy, sad, angry, afraid, tender, sarcastic, tired, excited, surprised, stern,
warm, worried, amused, whisper, composed. Each sets pitch, range, tempo, loudness, breath and rasp, scaled by
`intensity`. `interruption: {cut_at_word: 5}` cuts the line off after five words (no final lengthening or tail);
`{overlap_previous: 0.4}` starts it 0.4 s before the previous line ends. `takes: 3` renders three seeded takes
(they differ a little in tempo, pitch and accents) and reports them; `select_take` picks one.

### From text to timing

1. **Words to phonemes.** The profile's pronunciations, then a dictionary of about 300 common English words
   (function words reduced, contractions, numbers), then letter-to-sound rules (digraphs, magic e, vowel teams,
   r-colouring, -tion, -ed and -s endings, soft c and g). ARPAbet symbols with stress on vowels. Numbers are read
   out ("42" is "forty two").
2. **Durations.** Each phoneme has an inherent length; the line is scaled to the profile's words per minute and
   the direction's tempo (exactly proportional: twice the pace, half the speech time), unstressed and function
   word vowels are shorter, emphasised words longer, the last syllable before punctuation longer. Commas, full
   stops, questions and ellipses add pauses; so do directed pauses, breaths and laughs.
3. **Pitch.** Each phrase starts a little high and falls (declination); stressed syllables of content words get
   an accent; emphasised words a bigger one; questions rise at the end; exclamations lift. The emotion and the
   stress response move and widen it.
4. **Visemes.** Each phoneme maps to one of 15 mouth shapes; every shape rises before its phoneme and lingers
   after it (coarticulation, up to 60 ms into the neighbours), lip closures (M, P, B) and lip-teeth contacts
   (F, V) win over neighbours, the curves are smoothed, and each frame's weights sum to 1.

![One line under neutral and angry direction: words, phonemes coloured by viseme, the dominant viseme per frame, how open the mouth is, and the pitch targets](images/cinematic/phonemes_neutral_vs_angry.png)

### The voice

There is no text-to-speech engine in this build, so lines are spoken by a **procedural formant voice**: a
placeholder that sounds speech-like (not like a person) and follows the timeline exactly. A glottal pulse with
jitter and shimmer (more with age and rasp), aspiration noise (breathiness) and period-to-period rasp goes through
six formant resonators and a nasal branch that glide between each phoneme's targets (scaled for the vocal tract of
the profile). Consonants bend the vowels beside them towards where the tongue is; short, unstressed vowels fall
short of their targets; /p t k/ breathe out before a vowel; the voice creaks at the end of a phrase; a whisper has
no voice in it at all. Fricatives are noise bands, plosives a closure, a burst and aspiration; breaths and laughs
are shaped noise and pulses. Mono, 48 kHz, exactly `duration` long.

![The waveform of a synthesised line, its pitch targets, and the pitch measured back from the audio](images/cinematic/waveform_pitch.png)

**Recorded takes.** Set a line's `audio` to a `.wav` (any rate, mono or stereo). The director finds the pauses
in its loudness (10 ms frames, gaps of 120 ms or more), gives each stretch of speech whole words so each
stretch's share of the expected speaking time matches its share of the audio, then spreads words and phonemes
within a stretch by their expected lengths. Subtitles and lip sync then follow the recording.

**An external TTS.** If the environment variable `AUTBOT_TTS_COMMAND` is set (for example
`my-tts --request {in} --out {out}`), each line is sent to it: `{in}` is a JSON file
`{text, profile, direction, out}` and the command must write a `.wav` to `{out}`; the result is aligned like a
recording. It can only be set in the environment the engine starts in, never by a tool call. If the command
fails the built-in voice is used.

**Playback.** Lines play through one function, `cinematic::voice::play_line_audio`, on the dialogue bus
(`play_dialogue` in [AUDIO.md](AUDIO.md)) at priority 8, placed at the speaking actor: music, ambience and effects
duck under them, and stopping or skipping the cutscene stops its lines.

### Realignment and ripple

Changing a line's text, direction, take, voice or recording (`dialogue_line_set`, `direct_performance`,
`select_take`) re-times it, rewrites its words and subtitles, regenerates its lip sync on the speaking actor, and
**ripples** the sequence: every key, cut, line, event and marker at or after the line's old end moves by the
change in length, and the sequence gets longer or shorter by the same amount. Pass `ripple: false` to
`dialogue_line_set` to keep everything else where it is.

## Tools

| Tool | What it does |
| --- | --- |
| `cutscene_create {name, duration, fps?, letterbox?}` | An empty cutscene, saved to `cinematics/<name>.json`. |
| `cutscene_get {name, summary?}` | The whole sequence, or its tracks and counts. |
| `cutscene_list` | Every cutscene, and the one playing. |
| `cutscene_delete {name}` | Delete one. |
| `cutscene_set {name, sequence}` | Replace the whole sequence; untimed lines are timed. |
| `cutscene_add_track {name, kind, track}` | A camera, actor or light track. |
| `cutscene_add_key {name, kind, target?, channel?, key}` | A key on any track (see the tool's description for each kind). |
| `cutscene_remove_key {name, kind, target?, channel?, index \| t}` | Remove a key by index or nearest time. |
| `cutscene_play {name, from?, rate?, loop?, timeline?}` | Play. |
| `cutscene_stop {restore?}`, `cutscene_pause {paused?}` | Stop, pause or resume. |
| `cutscene_seek {t \| frames}` | Scrub or step frames. |
| `cutscene_state` | Time, frame, camera (lens, FOV, DOF), transition, fade, subtitle, actors (expressions, visemes), lights, environment, music. |
| `cutscene_preview {name, t \| times, path?, width?, height?, timeline?}` | Seek and take screenshots from the cutscene camera, with overlays. |
| `cutscene_validate {name, fix?}` | Missing entities, keys outside the sequence, cuts to missing cameras, overlapping lines of one speaker, cameras below the terrain, untimed lines, bad colours and settings. |
| `create_cutscene {name?, shots}` | A whole cutscene from a shot list: establishing, wide, medium, close_up, over_shoulder, two_shot, tracking. |
| `voice_profile_set {name, profile}`, `voice_profile_get`, `voice_profile_list`, `voice_profile_delete` | Voice profiles. |
| `dialogue_line_set {sequence?, id, speaker?, text?, voice?, start?, after?, gap?, audio?, direction?, ripple?}` | Add or change a line; re-time and ripple. |
| `direct_performance {sequence?, line, emotion?, intensity?, emphasis?, pauses?, breaths?, laughter?, interruption?, pace?, pitch?, takes?}` | Direct a line. |
| `select_take {sequence?, line, take}` | Use another take. |
| `dialogue_preview {sequence?, id, play?}` | Timings, phonemes, pitch, visemes, levels; plays the line. |
| `generate_facial_animation {sequence?, id}` | Viseme curves and expression keys (the emotion's pose, blinks) on the speaking actor. |
| `export_dialogue_wav {sequence?, id, path}` | The line's audio as a `.wav`. |

`sequence` defaults to the cutscene that is playing. Parameters in full: [tools-reference.md](tools-reference.md).

## Worked example

Two characters, a camera on each, one exchange, a light that comes on:

    spawn_entity {mesh: "cylinder", name: "Ann", position: [0, 0.85, 0], scale: [0.45, 1.7, 0.45], snap_to_ground: true, rotation: [90, 0, 0]}
    spawn_entity {mesh: "cylinder", name: "Bo",  position: [2, 0.85, 0], scale: [0.45, 1.7, 0.45], snap_to_ground: true, rotation: [270, 0, 0]}
    spawn_light  {position: [1, 3], preset: "lantern", name: "lantern"}
    voice_profile_set {name: "Ann", profile: {apparent_age: 40, timbre: "feminine", pace_wpm: 150}}
    voice_profile_set {name: "Bo",  profile: {apparent_age: 30, timbre: "masculine", texture: {roughness: 0.2}}}

    create_cutscene {name: "lantern", shots: [
      {framing: "establishing", subject: "Ann", other: "Bo"},
      {framing: "over_shoulder", subject: "Ann", other: "Bo", line: {speaker: "Ann", text: "Is it lit?"}},
      {framing: "close_up", subject: "Bo", other: "Ann", line: {speaker: "Bo", text: "Not yet. Give me a moment."}}]}

    cutscene_add_key {name: "lantern", kind: "light", target: "lantern", key: {t: 0, brightness: 0}}
    cutscene_add_key {name: "lantern", kind: "light", target: "lantern", key: {t: 6, brightness: 1.5}}
    direct_performance {sequence: "lantern", line: "line2", emotion: "amused", intensity: 0.6, emphasis: ["moment"]}
    cutscene_validate {name: "lantern"}
    cutscene_preview {name: "lantern", times: [1, 3, 5], timeline: true}
    cutscene_play {name: "lantern"}

`direct_performance` changes the length of line2 and the light key at 6 s moves with it if it came after the
line's old end.

## Checking without eyes or ears

- `cutscene_validate` before playing.
- `cutscene_state` at any time (or after `cutscene_seek`): which camera, where it is and what it aims at, the
  lens and its field of view, the depth of field, the transition and fade, the subtitle text, each actor's
  position, animation, look-at target, expression weights and strongest viseme.
- `dialogue_preview`: the duration, each word's start and end, phoneme timings, the pitch range, the viseme
  sequence as run lengths (`PPx4 aax7 ...`) and the audio's peak and RMS level. `audio_state` shows the line
  playing (`dialogue:<speaker>`), and `record_audio` captures the mix.
- `export_dialogue_wav` writes the audio for a tool that can listen.
- `poll_events` gives `cutscene_line` (with whether audio played), `cutscene_cut`, `cutscene_marker`,
  `cutscene_finished`.
- `cutscene_preview {times: [...], timeline: true}` for a picture with the strip that shows what is where.

The figures on this page are made by `cargo test cinematic_figures -- --ignored` (no GPU needed); the overlay
picture by `cargo test cinematic_overlay_preview -- --ignored` (needs a Vulkan device; lavapipe works). The demo
is rebuilt by `cargo test cinematic_write_demo -- --ignored`.

## Limits and honest status

- **Voice:** the built-in voice is a formant synthesiser: intelligible in rhythm and melody, robotic in sound.
  Use recorded takes or `AUTBOT_TTS_COMMAND` for real voices; timing, subtitles and lip sync work the same.
- **G2P:** rules and a small dictionary; unusual words and names may come out wrong. Fix them with the profile's
  `pronunciations`.
- **Faces:** no morph targets in the engine yet: viseme and expression weights are computed and exposed, not
  shown on a mesh.
- **Depth of field:** the renderer has no depth-of-field pass; aperture, focus distance and the near and far
  limits are reported (`dof.rendered: false`).
- **Transitions:** one view is rendered, so a dissolve is a soft camera move with a light dip rather than a true
  cross-fade of two pictures; a whip pan swings the view fast without motion blur.
- **Streaming:** the world streams around the player, not the cutscene camera; keep cutscenes near the player
  (or move the player there first).
