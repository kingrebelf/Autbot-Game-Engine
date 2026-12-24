//! The cinematic sequence: plain serde data, saved as `cinematics/<name>.json` and carried in scenes.
//!
//! Every key has a time `t` in seconds from the start of the sequence. Tracks are lists of keys; the
//! evaluator (eval.rs) turns a sequence and a time into a frame state without touching the engine.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;


#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    EaseInOut,
    #[default]
    CatmullRom,
    Step,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    #[default]
    Cut,
    Dissolve,
    FadeToBlack,
    Whip,
}

/// An entity named by id or by its name (resolved when the sequence plays).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum EntityRef {
    Id(u32),
    Name(String),
}

impl Default for EntityRef {
    fn default() -> Self {
        EntityRef::Id(0)
    }
}

impl std::fmt::Display for EntityRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntityRef::Id(i) => write!(f, "{i}"),
            EntityRef::Name(n) => write!(f, "{n}"),
        }
    }
}

/// Follow or aim at an entity, with an offset in the site frame (metres).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Tracking {
    pub entity: EntityRef,
    pub offset: [f32; 3],
}

fn d_one() -> f32 {
    1.0
}
fn d_fps() -> f32 {
    24.0
}
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}
fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CamKey {
    pub t: f32,
    /// Site-frame position, metres (an offset from the entity when the camera follows one).
    pub position: [f32; 3],
    /// Point the camera looks at. Without it `yaw` / `pitch` aim the camera.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<[f32; 3]>,
    /// Degrees; 0 faces -Z (north), 90 faces +X (east).
    pub yaw: f32,
    /// Degrees, positive looks up.
    pub pitch: f32,
    /// Degrees, positive rolls the camera clockwise (the horizon tilts the other way).
    pub roll: f32,
    /// Lens focal length, mm.
    pub focal_mm: f32,
    /// Sensor (film back) width, mm. 36 = full frame.
    pub sensor_mm: f32,
    /// f-stop for depth of field.
    pub aperture: f32,
    /// Metres to the plane in focus; 0 = the distance to `look_at` (or 10 m).
    pub focus_distance: f32,
    /// Easing from this key to the next; default: the track's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ease: Option<Easing>,
}

impl Default for CamKey {
    fn default() -> Self {
        CamKey { t: 0.0, position: [0.0, 2.0, 0.0], look_at: None, yaw: 0.0, pitch: 0.0, roll: 0.0, focal_mm: 35.0, sensor_mm: 36.0, aperture: 5.6, focus_distance: 0.0, ease: None }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct CameraTrack {
    pub name: String,
    pub keys: Vec<CamKey>,
    /// How keys are joined: catmull_rom (default, a smooth spline through every key), ease_in_out, linear, step.
    pub ease: Easing,
    /// Keys' positions are offsets from this entity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<Tracking>,
    /// Aim at this entity (plus offset) instead of the keys' look_at / yaw / pitch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at_entity: Option<Tracking>,
    /// How much the camera is held in the hand: 0 = locked off, 0.3 = a steady operator, 1 = running with it.
    #[serde(skip_serializing_if = "is_zero")]
    pub handheld: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cut {
    pub t: f32,
    pub camera: String,
    pub transition: Transition,
    /// Seconds the transition takes (centred on `t` for dissolve and fade_to_black, after `t` for whip).
    #[serde(skip_serializing_if = "is_zero")]
    pub duration: f32,
}

impl Default for Cut {
    fn default() -> Self {
        Cut { t: 0.0, camera: String::new(), transition: Transition::Cut, duration: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct TransformKey {
    pub t: f32,
    pub position: [f32; 3],
    /// yaw, pitch, roll in degrees (the entity's `rotation`).
    pub rotation: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ease: Option<Easing>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AnimKey {
    pub t: f32,
    pub clip: String,
    #[serde(default = "d_one")]
    pub speed: f32,
    #[serde(skip_serializing_if = "is_false")]
    pub once: bool,
    /// Seconds to blend from the previous clip (the engine blends over 0.25 s today).
    pub blend: f32,
}

impl Default for AnimKey {
    fn default() -> Self {
        AnimKey { t: 0.0, clip: String::new(), speed: 1.0, once: false, blend: 0.25 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct LookKey {
    pub t: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntityRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<[f32; 3]>,
    /// 0 = look ahead, 1 = fully at the target.
    pub weight: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ExprKey {
    pub t: f32,
    /// Named expression weights 0..1 (smile, frown, brow_raise, brow_down, eyes_wide, eyes_narrow, blink, jaw_clench, sneer...).
    pub weights: BTreeMap<String, f32>,
}

/// Viseme weights sampled at `fps` from `start` (generated from a dialogue line).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct VisemeClip {
    pub line: String,
    pub start: f32,
    pub fps: f32,
    /// One row per frame, 15 weights in the order of `phonemes::VISEMES`.
    pub frames: Vec<[f32; 15]>,
}

/// What an actor track spawns when its entity is missing at play time (self-contained demos).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct SpawnSpec {
    pub mesh: String,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub color: [f32; 3],
    pub snap_to_ground: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct ActorTrack {
    pub entity: EntityRef,
    /// The speaker name dialogue lines use for this actor (lip sync goes to the actor whose speaker matches).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spawn: Option<SpawnSpec>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub transform: Vec<TransformKey>,
    pub ease: Easing,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<AnimKey>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub look_at: Vec<LookKey>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expressions: Vec<ExprKey>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub visemes: Vec<VisemeClip>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pause {
    /// After this word (0-based index).
    pub after_word: usize,
    pub seconds: f32,
}

impl Default for Pause {
    fn default() -> Self {
        Pause { after_word: 0, seconds: 0.4 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Interruption {
    /// The line is cut off after this many words (0 = not cut).
    pub cut_at_word: usize,
    /// Start this many seconds before the previous line ends (overlap).
    pub overlap_previous: f32,
}

/// How a line is performed (direct_performance).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Direction {
    pub emotion: String,
    /// 0..1, how strongly the emotion shows.
    pub intensity: f32,
    /// Words to stress (lengthened, a pitch accent, louder).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub emphasis: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<Pause>,
    /// Breaths taken before these words (0-based indices; 0 = before the line).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breaths: Vec<usize>,
    /// Laughs after these words.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub laughter: Vec<Pause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interruption: Option<Interruption>,
    /// Tempo multiplier (1 = the profile's pace).
    pub pace: f32,
    /// Semitones up (+) or down (-).
    pub pitch: f32,
}

impl Default for Direction {
    fn default() -> Self {
        Direction { emotion: "neutral".into(), intensity: 0.5, emphasis: vec![], pauses: vec![], breaths: vec![], laughter: vec![], interruption: None, pace: 1.0, pitch: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct WordTime {
    pub word: String,
    pub start: f32,
    pub end: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DialogueLine {
    pub id: String,
    pub speaker: String,
    pub text: String,
    /// Voice profile (voices/<name>.json); default: the speaker's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voice: String,
    pub take: u32,
    /// Seconds from the start of the sequence.
    pub start: f32,
    pub direction: Direction,
    /// A recorded take (.wav) instead of the synthesised voice; its words are aligned to the audio.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub audio: String,
    /// Worked out by the voice director (realign): the line's length and its word timings, relative to `start`.
    pub duration: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTime>,
    /// Where the voice comes from in the world (default: the speaking actor).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
}

impl Default for DialogueLine {
    fn default() -> Self {
        DialogueLine { id: String::new(), speaker: String::new(), text: String::new(), voice: String::new(), take: 0, start: 0.0, direction: Direction::default(), audio: String::new(), duration: 0.0, words: vec![], position: None }
    }
}

impl DialogueLine {
    pub fn end(&self) -> f32 {
        self.start + self.duration
    }
    pub fn voice_name(&self) -> &str {
        if self.voice.is_empty() { &self.speaker } else { &self.voice }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct LightKey {
    pub t: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct LightTrack {
    pub entity: EntityRef,
    pub keys: Vec<LightKey>,
    pub ease: Easing,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct EnvKey {
    pub t: f32,
    /// Numeric settings interpolated between keys: time_of_day, fog_density, cloud_cover, rain, snow, wind.
    pub values: BTreeMap<String, f32>,
    /// A weather preset applied when the key is reached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<String>,
}

pub const ENV_KEYS: &[&str] = &["time_of_day", "fog_density", "cloud_cover", "rain", "snow", "wind"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MusicKey {
    pub t: f32,
    /// cue, stop or intensity
    pub action: String,
    /// The cue: a .wav path (played on the music bus) or a name a game listens for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cue: String,
    pub intensity: f32,
    #[serde(skip_serializing_if = "is_zero")]
    pub fade: f32,
}

impl Default for MusicKey {
    fn default() -> Self {
        MusicKey { t: 0.0, action: "cue".into(), cue: String::new(), intensity: 1.0, fade: 0.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SfxKey {
    pub t: f32,
    pub sound: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    pub volume: f32,
}

impl Default for SfxKey {
    fn default() -> Self {
        SfxKey { t: 0.0, sound: "tone".into(), position: None, volume: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EventKey {
    pub t: f32,
    /// emit (a script/agent event) or command (a console command)
    pub kind: String,
    /// The event name or the console command line.
    pub name: String,
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

impl Default for EventKey {
    fn default() -> Self {
        EventKey { t: 0.0, kind: "emit".into(), name: String::new(), data: serde_json::Value::Null }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Marker {
    pub t: f32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sequence {
    pub name: String,
    pub duration: f32,
    #[serde(default = "d_fps")]
    pub fps: f32,
    /// Letterbox aspect ratio (2.39 for scope); 0 = none.
    pub letterbox: f32,
    /// Draw subtitles.
    pub subtitles: bool,
    /// When set, the y of camera positions, look_at points and sound positions are heights above the ground at
    /// this [x, z] (one sample for the whole sequence), so a sequence works wherever the ground is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground_anchor: Option<[f32; 2]>,
    pub cameras: Vec<CameraTrack>,
    pub cuts: Vec<Cut>,
    pub actors: Vec<ActorTrack>,
    pub dialogue: Vec<DialogueLine>,
    pub lights: Vec<LightTrack>,
    pub environment: Vec<EnvKey>,
    pub music: Vec<MusicKey>,
    pub sfx: Vec<SfxKey>,
    pub events: Vec<EventKey>,
    pub markers: Vec<Marker>,
}

impl Default for Sequence {
    fn default() -> Self {
        Sequence {
            name: String::new(),
            duration: 10.0,
            fps: 24.0,
            letterbox: 0.0,
            subtitles: true,
            ground_anchor: None,
            cameras: vec![],
            cuts: vec![],
            actors: vec![],
            dialogue: vec![],
            lights: vec![],
            environment: vec![],
            music: vec![],
            sfx: vec![],
            events: vec![],
            markers: vec![],
        }
    }
}

pub fn check_name(n: &str) -> Result<(), String> {
    let ok = !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok {
        return Err(format!("name '{n}' must be 1-64 letters, digits, '_' or '-'"));
    }
    crate::robust::check_not_reserved(n)
}

impl Sequence {
    pub fn new(name: &str, duration: f32, fps: f32) -> Self {
        Sequence { name: name.into(), duration, fps, ..Default::default() }
    }

    /// Sort every track by time (keys may be added in any order).
    pub fn sort(&mut self) {
        let by = |a: f32, b: f32| a.total_cmp(&b);
        for c in &mut self.cameras {
            c.keys.sort_by(|a, b| by(a.t, b.t));
        }
        self.cuts.sort_by(|a, b| by(a.t, b.t));
        for a in &mut self.actors {
            a.transform.sort_by(|x, y| by(x.t, y.t));
            a.animations.sort_by(|x, y| by(x.t, y.t));
            a.look_at.sort_by(|x, y| by(x.t, y.t));
            a.expressions.sort_by(|x, y| by(x.t, y.t));
            a.visemes.sort_by(|x, y| by(x.start, y.start));
        }
        self.dialogue.sort_by(|a, b| by(a.start, b.start));
        for l in &mut self.lights {
            l.keys.sort_by(|a, b| by(a.t, b.t));
        }
        self.environment.sort_by(|a, b| by(a.t, b.t));
        self.music.sort_by(|a, b| by(a.t, b.t));
        self.sfx.sort_by(|a, b| by(a.t, b.t));
        self.events.sort_by(|a, b| by(a.t, b.t));
        self.markers.sort_by(|a, b| by(a.t, b.t));
    }

    /// Basic sanity of numbers and names (the structure itself is checked by serde).
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        if !(self.duration.is_finite() && self.duration > 0.0 && self.duration <= 3600.0) {
            return Err("duration must be between 0 and 3600 seconds".into());
        }
        if !(self.fps.is_finite() && (1.0..=240.0).contains(&self.fps)) {
            return Err("fps must be between 1 and 240".into());
        }
        if !(self.letterbox == 0.0 || (1.0..=4.0).contains(&self.letterbox)) {
            return Err("letterbox must be 0 (off) or an aspect ratio between 1 and 4, such as 2.39".into());
        }
        let mut names = std::collections::HashSet::new();
        for c in &self.cameras {
            if c.name.is_empty() || !names.insert(c.name.as_str()) {
                return Err(format!("camera names must be unique and not empty ('{}')", c.name));
            }
            for k in &c.keys {
                let nums = [k.t, k.yaw, k.pitch, k.roll, k.focal_mm, k.sensor_mm, k.aperture, k.focus_distance];
                if nums.iter().chain(k.position.iter()).chain(k.look_at.iter().flatten()).any(|x| !x.is_finite()) {
                    return Err(format!("camera {}: key numbers must be finite", c.name));
                }
                if !(1.0..=2000.0).contains(&k.focal_mm) || !(1.0..=100.0).contains(&k.sensor_mm) || !(0.5..=64.0).contains(&k.aperture) {
                    return Err(format!("camera {}: focal_mm 1..2000, sensor_mm 1..100, aperture 0.5..64", c.name));
                }
            }
        }
        let mut ids = std::collections::HashSet::new();
        for l in &self.dialogue {
            if l.id.is_empty() || !ids.insert(l.id.as_str()) {
                return Err(format!("dialogue line ids must be unique and not empty ('{}')", l.id));
            }
            if l.text.len() > 2000 {
                return Err(format!("line {}: text longer than 2000 characters", l.id));
            }
        }
        Ok(())
    }

    pub fn camera(&self, name: &str) -> Option<&CameraTrack> {
        self.cameras.iter().find(|c| c.name == name)
    }

    pub fn line(&self, id: &str) -> Option<&DialogueLine> {
        self.dialogue.iter().find(|l| l.id == id)
    }

    /// Shift everything at or after `from` by `delta` seconds (and the duration), except the dialogue line
    /// `except`. Keys between `from + delta` and `from` when shrinking are clamped to `from + delta`.
    /// This is the ripple edit: lengthening a line pushes what follows it later.
    pub fn ripple(&mut self, from: f32, delta: f32, except: &str) -> usize {
        if delta == 0.0 {
            return 0;
        }
        let eps = 1e-4;
        let mut n = 0usize;
        let mut sh = |t: &mut f32| {
            if *t >= from - eps {
                *t = (*t + delta).max(from + delta.min(0.0));
                n += 1;
            }
        };
        for c in &mut self.cameras {
            for k in &mut c.keys {
                sh(&mut k.t);
            }
        }
        for c in &mut self.cuts {
            sh(&mut c.t);
        }
        for a in &mut self.actors {
            for k in &mut a.transform {
                sh(&mut k.t);
            }
            for k in &mut a.animations {
                sh(&mut k.t);
            }
            for k in &mut a.look_at {
                sh(&mut k.t);
            }
            for k in &mut a.expressions {
                sh(&mut k.t);
            }
            for k in &mut a.visemes {
                if k.line != except {
                    sh(&mut k.start);
                }
            }
        }
        for l in &mut self.dialogue {
            if l.id != except {
                sh(&mut l.start);
            }
        }
        for l in &mut self.lights {
            for k in &mut l.keys {
                sh(&mut k.t);
            }
        }
        for k in &mut self.environment {
            sh(&mut k.t);
        }
        for k in &mut self.music {
            sh(&mut k.t);
        }
        for k in &mut self.sfx {
            sh(&mut k.t);
        }
        for k in &mut self.events {
            sh(&mut k.t);
        }
        for k in &mut self.markers {
            sh(&mut k.t);
        }
        self.duration = (self.duration + delta).max(0.1);
        n
    }

    /// Every key time on every track, by track label (for the timeline strip and figures).
    pub fn track_rows(&self) -> Vec<(String, Vec<f32>)> {
        let mut rows = vec![];
        for c in &self.cameras {
            rows.push((format!("cam {}", c.name), c.keys.iter().map(|k| k.t).collect()));
        }
        if !self.cuts.is_empty() {
            rows.push(("cuts".into(), self.cuts.iter().map(|k| k.t).collect()));
        }
        for a in &self.actors {
            let mut ts: Vec<f32> = a.transform.iter().map(|k| k.t).chain(a.animations.iter().map(|k| k.t)).chain(a.look_at.iter().map(|k| k.t)).chain(a.expressions.iter().map(|k| k.t)).collect();
            ts.sort_by(|a, b| a.total_cmp(b));
            let label = if a.speaker.is_empty() { format!("actor {}", a.entity) } else { format!("actor {}", a.speaker) };
            rows.push((label, ts));
        }
        if !self.dialogue.is_empty() {
            rows.push(("dialogue".into(), self.dialogue.iter().map(|l| l.start).collect()));
        }
        for l in &self.lights {
            rows.push((format!("light {}", l.entity), l.keys.iter().map(|k| k.t).collect()));
        }
        if !self.environment.is_empty() {
            rows.push(("environment".into(), self.environment.iter().map(|k| k.t).collect()));
        }
        if !self.music.is_empty() {
            rows.push(("music".into(), self.music.iter().map(|k| k.t).collect()));
        }
        if !self.sfx.is_empty() {
            rows.push(("sfx".into(), self.sfx.iter().map(|k| k.t).collect()));
        }
        if !self.events.is_empty() || !self.markers.is_empty() {
            rows.push(("events".into(), self.events.iter().map(|k| k.t).chain(self.markers.iter().map(|k| k.t)).collect()));
        }
        rows
    }
}

/// One problem `validate` found.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Issue {
    pub level: &'static str,
    pub track: String,
    pub message: String,
}

/// Check a sequence against the world: `exists` says whether an entity reference resolves, `ground` gives the
/// ground height at (x, z) when known, `entity_pos` the position of an entity (for followed cameras).
pub fn validate(s: &Sequence, y0: f32, exists: &dyn Fn(&EntityRef) -> bool, ground: &dyn Fn(f32, f32) -> Option<f32>, entity_pos: &dyn Fn(&EntityRef) -> Option<[f32; 3]>) -> Vec<Issue> {
    let mut out = vec![];
    let mut issue = |level: &'static str, track: String, message: String| out.push(Issue { level, track, message });
    if let Err(e) = s.check() {
        issue("error", "sequence".into(), e);
    }
    let dur = s.duration + 1e-3;
    let beyond = |t: f32| t < -1e-3 || t > dur;
    for c in &s.cameras {
        let tr = format!("camera {}", c.name);
        if c.keys.is_empty() {
            issue("warning", tr.clone(), "has no keys".into());
        }
        for k in &c.keys {
            if beyond(k.t) {
                issue("error", tr.clone(), format!("key at {:.2}s is outside 0..{:.2}s", k.t, s.duration));
            }
            let base = match &c.follow {
                Some(f) => entity_pos(&f.entity).map(|p| [p[0] + f.offset[0], p[1] + f.offset[1], p[2] + f.offset[2]]),
                None => Some([0.0; 3]),
            };
            if let Some(b) = base {
                let lift = if c.follow.is_some() { 0.0 } else { y0 };
                let p = [b[0] + k.position[0], b[1] + k.position[1] + lift, b[2] + k.position[2]];
                if let Some(g) = ground(p[0], p[2])
                    && p[1] < g + 0.2 {
                        issue("error", tr.clone(), format!("key at {:.2}s is below the terrain (camera y {:.2}, ground {:.2})", k.t, p[1], g));
                    }
            }
        }
        for t in [&c.follow, &c.look_at_entity].into_iter().flatten() {
            if !exists(&t.entity) {
                issue("error", tr.clone(), format!("tracks entity {} which does not exist", t.entity));
            }
        }
    }
    if s.cuts.is_empty() && s.cameras.len() > 1 {
        issue("warning", "cuts".into(), "several cameras but no cut track: the first camera is used throughout".into());
    }
    for c in &s.cuts {
        if beyond(c.t) {
            issue("error", "cuts".into(), format!("cut at {:.2}s is outside 0..{:.2}s", c.t, s.duration));
        }
        if s.camera(&c.camera).is_none() {
            issue("error", "cuts".into(), format!("cut at {:.2}s names camera '{}' which does not exist", c.t, c.camera));
        }
    }
    for a in &s.actors {
        let tr = format!("actor {}", a.entity);
        if !exists(&a.entity) && a.spawn.is_none() {
            issue("error", tr.clone(), format!("entity {} does not exist", a.entity));
        }
        let ts = a.transform.iter().map(|k| k.t).chain(a.animations.iter().map(|k| k.t)).chain(a.look_at.iter().map(|k| k.t)).chain(a.expressions.iter().map(|k| k.t));
        for t in ts {
            if beyond(t) {
                issue("error", tr.clone(), format!("key at {t:.2}s is outside 0..{:.2}s", s.duration));
            }
        }
        for l in &a.look_at {
            if let Some(e) = &l.entity
                && !exists(e) {
                    issue("error", tr.clone(), format!("looks at entity {e} which does not exist"));
                }
        }
    }
    let mut by_speaker: BTreeMap<&str, Vec<&DialogueLine>> = BTreeMap::new();
    for l in &s.dialogue {
        let tr = format!("dialogue {}", l.id);
        if l.text.trim().is_empty() {
            issue("error", tr.clone(), "has no text".into());
        }
        if l.duration <= 0.0 {
            issue("warning", tr.clone(), "has not been timed yet (dialogue_line_set or cutscene_validate {fix: true} times it)".into());
        }
        if beyond(l.start) || l.end() > dur {
            issue("error", tr.clone(), format!("runs {:.2}..{:.2}s, outside 0..{:.2}s", l.start, l.end(), s.duration));
        }
        by_speaker.entry(l.speaker.as_str()).or_default().push(l);
    }
    for (sp, mut ls) in by_speaker {
        ls.sort_by(|a, b| a.start.total_cmp(&b.start));
        for w in ls.windows(2) {
            if w[1].start < w[0].end() - 0.01 {
                issue("error", format!("dialogue {}", w[1].id), format!("{sp} is still speaking line {} until {:.2}s when line {} starts at {:.2}s", w[0].id, w[0].end(), w[1].id, w[1].start));
            }
        }
    }
    for l in &s.lights {
        if !exists(&l.entity) {
            issue("error", format!("light {}", l.entity), format!("entity {} does not exist", l.entity));
        }
        for k in &l.keys {
            if beyond(k.t) {
                issue("error", format!("light {}", l.entity), format!("key at {:.2}s is outside the sequence", k.t));
            }
            if let Some(c) = &k.color
                && crate::game_ui::color(c).is_err() {
                    issue("error", format!("light {}", l.entity), format!("colour '{c}' is not #rrggbb"));
                }
        }
    }
    for k in &s.environment {
        for key in k.values.keys() {
            if !ENV_KEYS.contains(&key.as_str()) {
                issue("error", "environment".into(), format!("'{key}' is not one of {}", ENV_KEYS.join(", ")));
            }
        }
        if let Some(w) = &k.weather
            && !crate::settings::WEATHER_PRESETS.contains(&w.as_str()) {
                issue("error", "environment".into(), format!("weather '{w}' is not one of {}", crate::settings::WEATHER_PRESETS.join(", ")));
            }
    }
    let mut times: Vec<(&str, f32)> = vec![];
    times.extend(s.environment.iter().map(|k| ("environment", k.t)));
    times.extend(s.music.iter().map(|k| ("music", k.t)));
    times.extend(s.sfx.iter().map(|k| ("sfx", k.t)));
    times.extend(s.events.iter().map(|k| ("events", k.t)));
    times.extend(s.markers.iter().map(|k| ("markers", k.t)));
    for (tr, t) in times {
        if beyond(t) {
            issue("error", tr.into(), format!("key at {t:.2}s is outside 0..{:.2}s", s.duration));
        }
    }
    for k in &s.music {
        if !["cue", "stop", "intensity"].contains(&k.action.as_str()) {
            issue("error", "music".into(), format!("action '{}' is not cue, stop or intensity", k.action));
        }
    }
    for k in &s.events {
        if !["emit", "command"].contains(&k.kind.as_str()) {
            issue("error", "events".into(), format!("kind '{}' is not emit or command", k.kind));
        }
    }
    out
}
