//! Cinematics: a sequencer (cameras, cuts, actors, dialogue, lights, environment, music, sound, events) and
//! a voice director (voice profiles, performance direction, phonemes, visemes, a procedural voice, recorded
//! takes). See docs/CINEMATICS.md.
//!
//! - timeline.rs: the sequence (serde JSON) and ripple edits, validation
//! - eval.rs: sequence + time -> frame state, pure
//! - phonemes.rs: text -> phonemes -> visemes
//! - voice.rs: profiles, direction, timing, recordings, playback (`play_line_audio`)
//! - synth.rs: the formant voice
//! - shots.rs: shot lists -> sequences
//! - overlay.rs: subtitles, letterbox, fades, the timeline strip (through game_ui)
//! - tools.rs: the agent tools
//!
//! The engine holds one `Cinematic`; `tick` drives playback each frame, `camera_override` takes the camera.

pub mod eval;
pub mod overlay;
pub mod phonemes;
pub mod shots;
pub mod synth;
pub mod timeline;
pub mod tools;
pub mod voice;

#[cfg(test)]
mod figures;
#[cfg(test)]
mod tests;

use crate::engine::Engine;
use eval::{Fired, Frame};
use glam::{DVec3, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use timeline::{EntityRef, Sequence};
use voice::{Rendered, VoiceProfile};

/// Frames per second of generated viseme curves.
pub const VISEME_FPS: f32 = 30.0;

/// What a cutscene changed, to put back when it stops with `restore`.
/// An entity as it was: position, rotation, clip, light.
type Saved = ([f32; 3], [f32; 3], String, Option<crate::lights::EntityLight>);

#[derive(Default, Clone)]
struct Restore {
    entities: HashMap<u32, Saved>,
    settings: BTreeMap<String, f32>,
    weather: Option<String>,
}

pub struct Playback {
    pub name: String,
    pub t: f32,
    pub rate: f32,
    pub playing: bool,
    pub looping: bool,
    /// Draw the editor timeline strip.
    pub timeline: bool,
    /// Lines already started in this pass (not started again until the time goes back before them).
    spoken: HashSet<String>,
    restore: Restore,
    /// Entities the sequence resolved (actor index -> id).
    pub actor_ids: Vec<Option<u32>>,
    skip_held: bool,
}

pub struct Cinematic {
    /// Folder holding cinematics/ and voices/ (the working directory).
    pub root: PathBuf,
    pub sequences: BTreeMap<String, Sequence>,
    pub voices: BTreeMap<String, VoiceProfile>,
    rendered: HashMap<u64, Arc<Rendered>>,
    pub play: Option<Playback>,
    /// The window's aspect ratio (set each frame by the renderer's frame builder).
    pub aspect: f32,
    pub last: Option<Frame>,
    /// Overlay widgets are on screen (to take them down once).
    overlay_up: bool,
    /// Dialogue lines this cutscene started on the dialogue bus (stopped when it stops or is skipped).
    pub line_handles: Vec<u64>,
}

impl Default for Cinematic {
    fn default() -> Self {
        Cinematic { root: PathBuf::from("."), sequences: BTreeMap::new(), voices: BTreeMap::new(), rendered: HashMap::new(), play: None, aspect: 16.0 / 9.0, last: None, overlay_up: false, line_handles: Vec::new() }
    }
}

impl Cinematic {
    #[cfg(test)]
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Cinematic { root: root.into(), ..Default::default() }
    }

    fn seq_path(&self, name: &str) -> PathBuf {
        self.root.join("cinematics").join(format!("{name}.json"))
    }

    fn voice_path(&self, name: &str) -> PathBuf {
        self.root.join("voices").join(format!("{name}.json"))
    }

    /// A sequence by name: in memory, or read from cinematics/<name>.json.
    pub fn get(&mut self, name: &str) -> Result<&mut Sequence, String> {
        timeline::check_name(name)?;
        if !self.sequences.contains_key(name) {
            let p = self.seq_path(name);
            let text = std::fs::read_to_string(&p).map_err(|_| {
                let names = self.list();
                let hint = crate::settings::suggest(name, names.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                format!("no cutscene '{name}'{hint}; cutscene_list shows them")
            })?;
            let mut s: Sequence = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
            s.name = name.into();
            s.sort();
            self.sequences.insert(name.into(), s);
        }
        Ok(self.sequences.get_mut(name).unwrap())
    }

    /// Write a sequence to cinematics/<name>.json (and keep it in memory).
    pub fn put(&mut self, mut s: Sequence) -> Result<(), String> {
        s.sort();
        s.check()?;
        let p = self.seq_path(&s.name);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
        }
        let text = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
        std::fs::write(&p, text).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
        self.sequences.insert(s.name.clone(), s);
        Ok(())
    }

    pub fn save(&mut self, name: &str) -> Result<(), String> {
        let s = self.get(name)?.clone();
        self.put(s)
    }

    /// Names in memory and on disk.
    pub fn list(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = self.sequences.keys().cloned().collect();
        if let Ok(rd) = std::fs::read_dir(self.root.join("cinematics")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("json")
                    && let Some(s) = p.file_stem().and_then(|s| s.to_str())
                        && timeline::check_name(s).is_ok() {
                            names.insert(s.to_string());
                        }
            }
        }
        names.into_iter().collect()
    }

    pub fn delete(&mut self, name: &str) -> Result<bool, String> {
        timeline::check_name(name)?;
        let a = self.sequences.remove(name).is_some();
        let b = std::fs::remove_file(self.seq_path(name)).is_ok();
        if self.play.as_ref().is_some_and(|p| p.name == name) {
            self.play = None;
        }
        Ok(a || b)
    }

    /// A voice name made safe for a file name ("Old Tom" -> "old_tom").
    pub fn voice_id(name: &str) -> String {
        let s: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        if timeline::check_name(&s).is_ok() { s } else { "voice".into() }
    }

    /// A voice profile: in memory, voices/<name>.json, a case-insensitive match, or a default for that name.
    pub fn voice(&mut self, name: &str) -> VoiceProfile {
        let id = Self::voice_id(name);
        if let Some(v) = self.voices.get(&id) {
            return v.clone();
        }
        for cand in [id.clone(), id.to_ascii_lowercase()] {
            if let Ok(text) = std::fs::read_to_string(self.voice_path(&cand))
                && let Ok(mut v) = serde_json::from_str::<VoiceProfile>(&text) {
                    v.name = cand.clone();
                    self.voices.insert(id.clone(), v.clone());
                    return v;
                }
        }
        if let Some((_, v)) = self.voices.iter().find(|(k, _)| k.eq_ignore_ascii_case(&id)) {
            return v.clone();
        }
        VoiceProfile { name: id, ..Default::default() }
    }

    pub fn voice_exists(&self, name: &str) -> bool {
        let id = Self::voice_id(name);
        self.voices.contains_key(&id) || self.voice_path(&id).exists() || self.voice_path(&id.to_ascii_lowercase()).exists()
    }

    pub fn put_voice(&mut self, v: VoiceProfile) -> Result<(), String> {
        v.check()?;
        let p = self.voice_path(&v.name);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
        self.voices.insert(v.name.clone(), v);
        Ok(())
    }

    pub fn list_voices(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = self.voices.keys().cloned().collect();
        if let Ok(rd) = std::fs::read_dir(self.root.join("voices")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("json")
                    && let Some(s) = p.file_stem().and_then(|s| s.to_str()) {
                        names.insert(s.to_string());
                    }
            }
        }
        names.into_iter().collect()
    }

    pub fn delete_voice(&mut self, name: &str) -> bool {
        let id = Self::voice_id(name);
        let a = self.voices.remove(&id).is_some();
        let b = std::fs::remove_file(self.voice_path(&id)).is_ok();
        a || b
    }

    /// The line's performance and audio (cached by everything that affects them).
    pub fn render(&mut self, line: &timeline::DialogueLine) -> Result<Arc<Rendered>, String> {
        let p = self.voice(line.voice_name());
        let key = voice::line_key(line, &p);
        if let Some(r) = self.rendered.get(&key) {
            return Ok(r.clone());
        }
        let r = Arc::new(voice::render_line(line, &p, &self.root)?);
        if self.rendered.len() >= 64 {
            self.rendered.clear();
        }
        self.rendered.insert(key, r.clone());
        Ok(r)
    }

    /// Re-time a line from its text, direction, take and voice; write its words, regenerate the lip sync of the
    /// actor speaking it, and ripple what follows by the change in length. Returns (delta seconds, keys moved).
    pub fn realign(&mut self, seq: &str, id: &str, ripple: bool) -> Result<(f32, usize), String> {
        let line = self.get(seq)?.line(id).cloned().ok_or(format!("no line '{id}' in '{seq}'"))?;
        let r = self.render(&line)?;
        let s = self.get(seq)?;
        let old = line.duration;
        let new = r.perf.duration;
        let delta = new - old;
        let mut moved = 0;
        if ripple && old > 0.0 && delta.abs() > 1e-4 {
            moved = s.ripple(line.end(), delta, id);
        }
        if let Some(l) = s.dialogue.iter_mut().find(|l| l.id == id) {
            l.duration = new;
            l.words = r.perf.words.iter().map(|w| timeline::WordTime { word: w.word.clone(), start: (w.start * 1000.0).round() / 1000.0, end: (w.end * 1000.0).round() / 1000.0 }).collect();
        }
        let start = s.line(id).map(|l| l.start).unwrap_or(0.0);
        if s.line(id).is_some_and(|l| l.end() > s.duration) {
            s.duration = s.line(id).unwrap().end() + 0.5;
        }
        // lip sync for the actor whose speaker matches
        let speaker = line.speaker.clone();
        if let Some(a) = s.actors.iter_mut().find(|a| !a.speaker.is_empty() && a.speaker.eq_ignore_ascii_case(&speaker)) {
            a.visemes.retain(|c| c.line != id);
            a.visemes.push(timeline::VisemeClip { line: id.into(), start, fps: VISEME_FPS, frames: r.perf.visemes(VISEME_FPS) });
            a.visemes.sort_by(|x, y| x.start.total_cmp(&y.start));
        }
        // viseme clips of other lines follow their lines' starts
        let starts: HashMap<String, f32> = s.dialogue.iter().map(|l| (l.id.clone(), l.start)).collect();
        for a in &mut s.actors {
            for c in &mut a.visemes {
                if let Some(st) = starts.get(&c.line) {
                    c.start = *st;
                }
            }
        }
        Ok((delta, moved))
    }

    /// A cutscene holds the camera (playing or paused): player input is ignored.
    pub fn takes_input(&self) -> bool {
        self.play.is_some()
    }

    /// The camera's up vector rolled by the active camera's roll (degrees, clockwise).
    pub fn roll_up(&self, fwd: Vec3, up: Vec3) -> Vec3 {
        match (&self.play, self.last.as_ref().and_then(|f| f.camera.as_ref())) {
            (Some(_), Some(c)) if c.roll.abs() > 1e-3 => glam::Quat::from_axis_angle(fwd.normalize_or_zero(), -c.roll.to_radians()) * up,
            _ => up,
        }
    }
}

// ------------------------------------------------------------------ the engine side

/// An entity: id, position in the site frame (on the ground when it snaps), yaw, height.
pub fn entity_place(e: &Engine, r: &EntityRef) -> Option<(u32, [f32; 3], f32, f32)> {
    let c = e.scripts.ctx.borrow();
    let x = match r {
        EntityRef::Id(id) => c.entities.iter().find(|x| x.id == *id),
        EntityRef::Name(n) => c.entities.iter().find(|x| &x.name == n),
    }?;
    let mut p = x.position;
    if x.snap_to_ground {
        p[1] += e.ground(p[0], p[2]);
    }
    Some((x.id, p, x.rotation[0], x.scale[1]))
}

/// Where the camera is, where it looks (the body frame) and its vertical field of view, while a cutscene runs.
pub fn camera_override(e: &Engine) -> Option<(DVec3, DVec3, Option<f32>)> {
    e.cinematic.play.as_ref()?;
    let c = e.cinematic.last.as_ref()?.camera.as_ref()?;
    let site = e.site();
    let p = DVec3::new(c.position[0] as f64, c.position[1] as f64, c.position[2] as f64);
    let d = DVec3::new(c.direction[0] as f64, c.direction[1] as f64, c.direction[2] as f64);
    let eye = site.to_body(p);
    let ahead = site.to_body(p + d * 10.0);
    let look = (ahead - eye).normalize_or(DVec3::NEG_Z);
    let aspect = if e.cinematic.aspect.is_finite() && e.cinematic.aspect > 0.1 { e.cinematic.aspect } else { 16.0 / 9.0 };
    Some((eye, look, Some(eval::vfov_deg(c.hfov_deg, aspect).clamp(1.0, 170.0))))
}

/// Start a cutscene.
pub fn play(e: &mut Engine, name: &str, from: f32, rate: f32, looping: bool, timeline: bool) -> Result<Value, String> {
    stop(e, false, false);
    let s = e.cinematic.get(name)?.clone();
    // actors: find (or spawn) their entities
    let mut ids = vec![];
    for a in &s.actors {
        let id = match entity_place(e, &a.entity) {
            Some((id, ..)) => Some(id),
            None => match &a.spawn {
                Some(sp) => {
                    let name = match &a.entity {
                        EntityRef::Name(n) => n.clone(),
                        EntityRef::Id(i) => format!("actor{i}"),
                    };
                    let scale = if sp.scale == [0.0; 3] { [0.5, 1.7, 0.5] } else { sp.scale };
                    let mesh = if sp.mesh.is_empty() { "cylinder".to_string() } else { sp.mesh.clone() };
                    let r = crate::tools::call(e, "spawn_entity", &json!({"mesh": mesh, "name": name, "position": sp.position, "rotation": sp.rotation, "scale": scale, "color": sp.color, "snap_to_ground": sp.snap_to_ground, "tags": ["cutscene", format!("cutscene:{}", s.name)]})).map_err(|er| er.message)?;
                    r["id"].as_u64().map(|i| i as u32)
                }
                None => None,
            },
        };
        ids.push(id);
    }
    // what the cutscene will change, to restore it later if asked
    let mut restore = Restore::default();
    {
        let c = e.scripts.ctx.borrow();
        let mut touched: Vec<u32> = ids.iter().flatten().copied().collect();
        for l in &s.lights {
            if let Some((id, ..)) = entity_place_ctx(&c, &l.entity) {
                touched.push(id);
            }
        }
        for id in touched {
            if let Some(x) = c.entities.iter().find(|x| x.id == id) {
                restore.entities.insert(id, (x.position, x.rotation, x.animation.clone(), x.light.clone()));
            }
        }
    }
    let sv = serde_json::to_value(&e.settings).unwrap_or(Value::Null);
    for k in s.environment.iter().flat_map(|k| k.values.keys()) {
        if let Some(v) = sv.get(k).and_then(|v| v.as_f64()) {
            restore.settings.insert(k.clone(), v as f32);
        }
    }
    if s.environment.iter().any(|k| k.weather.is_some()) {
        restore.weather = sv.get("weather").and_then(|v| v.as_str()).map(String::from);
    }
    let from = from.clamp(0.0, s.duration);
    // lines already under way at `from` are not started again
    let spoken = s.dialogue.iter().filter(|l| l.start < from - 1e-4).map(|l| l.id.clone()).collect();
    e.cinematic.play = Some(Playback { name: name.into(), t: from, rate, playing: true, looping, timeline, spoken, restore, actor_ids: ids, skip_held: true });
    let t = e.time;
    e.agent.emit(t, "cutscene_started", json!({"name": name, "duration": s.duration, "from": from}));
    // things exactly at `from` happen now
    fire(e, &s, from - 1e-4, from);
    apply(e, from);
    Ok(json!({"playing": name, "duration": s.duration, "from": from, "rate": rate, "loop": looping}))
}

fn entity_place_ctx(c: &crate::script::ScriptCtx, r: &EntityRef) -> Option<(u32, [f32; 3])> {
    let x = match r {
        EntityRef::Id(id) => c.entities.iter().find(|x| x.id == *id),
        EntityRef::Name(n) => c.entities.iter().find(|x| &x.name == n),
    }?;
    Some((x.id, x.position))
}

/// Stop the cutscene: the camera goes back to the player. `restore` also puts back what it moved and changed.
pub fn stop(e: &mut Engine, restore: bool, finished: bool) -> Option<String> {
    let p = e.cinematic.play.take()?;
    if restore {
        let mut c = e.scripts.ctx.borrow_mut();
        for x in c.entities.iter_mut() {
            if let Some((pos, rot, anim, light)) = p.restore.entities.get(&x.id) {
                x.position = *pos;
                x.rotation = *rot;
                x.animation = anim.clone();
                x.light = light.clone();
            }
        }
        drop(c);
        set_env(e, &p.restore.settings);
        if let Some(w) = &p.restore.weather {
            let _ = crate::tools::call(e, "set_settings", &json!({"weather": w}));
        }
    }
    for h in std::mem::take(&mut e.cinematic.line_handles) {
        crate::audio::stop_dialogue(e, h);
    }
    overlay::clear(e);
    e.cinematic.overlay_up = false;
    e.scripts.ctx.borrow_mut().cutscene_playing = false;
    let t = e.time;
    if finished {
        e.agent.emit(t, "cutscene_finished", json!({"name": p.name, "t": p.t}));
    } else {
        e.agent.emit(t, "cutscene_finished", json!({"name": p.name, "t": p.t, "stopped": true}));
    }
    Some(p.name)
}

/// The player skipped (Esc or the skip_cutscene action): jump to the end state and stop.
pub fn skip(e: &mut Engine) {
    let Some(p) = e.cinematic.play.as_ref() else { return };
    let name = p.name.clone();
    let from = p.t;
    if let Ok(s) = e.cinematic.get(&name).map(|s| s.clone()) {
        // the sequence's end state: transforms, lights, environment (sounds and lines are not played)
        apply(e, s.duration);
        let t = e.time;
        e.agent.emit(t, "cutscene_skipped", json!({"name": name, "t": from}));
    }
    stop(e, false, true);
}

fn set_env(e: &mut Engine, vals: &BTreeMap<String, f32>) {
    for (k, v) in vals {
        let s = &mut e.settings;
        match k.as_str() {
            "time_of_day" => s.time_of_day = v.rem_euclid(24.0),
            "fog_density" => s.fog_density = v.max(0.0),
            "cloud_cover" => s.cloud_cover = v.clamp(0.0, 1.0),
            "rain" => s.rain = v.clamp(0.0, 1.0),
            "snow" => s.snow = v.clamp(0.0, 1.0),
            "wind" => s.wind = v.max(0.0),
            _ => {}
        }
    }
}

/// Carry out the instants in (t0, t1].
fn fire(e: &mut Engine, s: &Sequence, t0: f32, t1: f32) {
    let now = e.time;
    let audible = e.cinematic.play.as_ref().is_some_and(|p| p.playing && p.rate > 0.4 && p.rate < 2.5);
    for (t, f) in eval::fired_between(s, t0, t1) {
        match f {
            Fired::Cut(cam) => e.agent.emit(now, "cutscene_cut", json!({"name": s.name, "t": t, "camera": cam})),
            Fired::Anim { actor, key } => {
                let id = e.cinematic.play.as_ref().and_then(|p| p.actor_ids.get(actor).copied().flatten());
                if let Some(id) = id {
                    let mut c = e.scripts.ctx.borrow_mut();
                    if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
                        x.animation = key.clip.clone();
                        x.animation_speed = key.speed;
                        x.animation_once = key.once;
                    }
                }
            }
            Fired::Line(id) => {
                let already = e.cinematic.play.as_ref().is_some_and(|p| p.spoken.contains(&id));
                if already {
                    continue;
                }
                if let Some(p) = e.cinematic.play.as_mut() {
                    p.spoken.insert(id.clone());
                }
                let Some(line) = s.line(&id).cloned() else { continue };
                // where the voice comes from: the line's position, or the speaking actor
                let actor = s.actors.iter().position(|a| a.speaker.eq_ignore_ascii_case(&line.speaker));
                let actor_id = actor.and_then(|i| e.cinematic.play.as_ref().and_then(|p| p.actor_ids.get(i).copied().flatten()));
                let pos = line.position.or_else(|| actor_id.and_then(|id| entity_place(e, &EntityRef::Id(id)).map(|p| [p.1[0], p.1[1] + p.3 * 0.42, p.1[2]])));
                let mut played = false;
                if audible {
                    match e.cinematic.render(&line) {
                        Ok(r) => {
                            let h = voice::play_line_audio(e, r.audio.clone(), &line.speaker, pos, 8);
                            if let Some(h) = h {
                                e.cinematic.line_handles.push(h);
                            }
                            played = h.is_some();
                        }
                        Err(er) => e.console.print(format!("cutscene {}: line {id}: {er}", s.name)),
                    }
                }
                e.agent.emit(now, "cutscene_line", json!({"name": s.name, "line": id, "speaker": line.speaker, "text": line.text, "start": line.start, "duration": line.duration, "entity": actor_id, "audio": played}));
            }
            Fired::Music(k) => {
                if audible {
                    // a .wav cue plays on the music bus; a state name (explore, tension, combat...) drives the
                    // adaptive score; intensity and stop act on the score; other names are only events
                    let call = match k.action.as_str() {
                        "cue" if k.cue.to_ascii_lowercase().ends_with(".wav") => Some(("play_sound", json!({"sound": k.cue, "bus": "music", "volume": k.intensity.clamp(0.0, 4.0)}))),
                        "cue" if crate::audio_music::STATES.contains(&k.cue.as_str()) => Some(("set_music", json!({"state": k.cue, "intensity": k.intensity.clamp(0.0, 1.0)}))),
                        "intensity" => Some(("set_music", json!({"intensity": k.intensity.clamp(0.0, 1.0)}))),
                        "stop" => Some(("set_music", json!({"state": "off"}))),
                        _ => None,
                    };
                    if let Some((tool, args)) = call
                        && let Err(er) = crate::tools::call(e, tool, &args) {
                            e.console.print(format!("cutscene {}: music: {}", s.name, er.message));
                        }
                }
                e.agent.emit(now, "cutscene_music", json!({"name": s.name, "action": k.action, "cue": k.cue, "intensity": k.intensity, "fade": k.fade}));
            }
            Fired::Sfx(k) => {
                if audible {
                    let mut p = json!({"sound": k.sound, "volume": k.volume.clamp(0.0, 4.0)});
                    if let Some(pos) = k.position {
                        let y0 = s.ground_anchor.map(|a| e.ground(a[0], a[1])).unwrap_or(0.0);
                        p["position"] = json!([pos[0], pos[1] + y0, pos[2]]);
                    }
                    if let Err(er) = crate::tools::call(e, "play_sound", &p) {
                        e.console.print(format!("cutscene {}: sfx: {}", s.name, er.message));
                    }
                }
            }
            Fired::Event(k) => match k.kind.as_str() {
                "command" => match e.exec(&k.name) {
                    Ok(out) if !out.is_empty() => e.console.print(out),
                    Err(er) => e.console.print(format!("cutscene {}: command '{}': {er}", s.name, k.name)),
                    _ => {}
                },
                _ => {
                    e.scripts.ctx.borrow_mut().emitted.push((k.name.clone(), k.data.clone()));
                    e.agent.emit(now, "cutscene_event", json!({"name": s.name, "event": k.name, "data": k.data, "t": t}));
                }
            },
            Fired::Marker(m) => e.agent.emit(now, "cutscene_marker", json!({"name": s.name, "marker": m, "t": t})),
            Fired::Weather(w) => {
                let _ = crate::tools::call(e, "set_settings", &json!({"weather": w}));
            }
        }
    }
}

/// Evaluate at t and drive the engine: camera (read by the renderer), actors, lights, environment, overlays.
pub fn apply(e: &mut Engine, t: f32) {
    let Some(name) = e.cinematic.play.as_ref().map(|p| p.name.clone()) else { return };
    let frame = {
        let Some(s) = e.cinematic.sequences.get(&name) else { return };
        let locate = |r: &EntityRef| entity_place(e, r).map(|p| p.1);
        let y0 = s.ground_anchor.map(|a| e.ground(a[0], a[1])).unwrap_or(0.0);
        eval::eval_full(s, t, &locate, y0)
    };
    let ids = e.cinematic.play.as_ref().map(|p| p.actor_ids.clone()).unwrap_or_default();
    // actors
    {
        let look_targets: Vec<Option<[f32; 3]>> = frame.actors.iter().map(|a| a.look_at.as_ref().and_then(|l| l.point.or_else(|| l.entity.as_ref().and_then(|r| entity_place(e, r).map(|p| p.1))))).collect();
        let mut c = e.scripts.ctx.borrow_mut();
        for (i, a) in frame.actors.iter().enumerate() {
            let Some(id) = ids.get(i).copied().flatten() else { continue };
            let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { continue };
            if let Some(p) = a.position {
                x.position = p;
            }
            if let Some(r) = a.rotation {
                x.rotation = r;
            }
            // turn towards what the actor looks at (by the look weight) when no transform key sets the yaw
            if let (Some(l), Some(tg), None) = (&a.look_at, look_targets[i], a.rotation) {
                let (yaw, _) = eval::yaw_pitch_of([tg[0] - x.position[0], 0.0, tg[2] - x.position[2]]);
                let mut d = yaw - x.rotation[0];
                while d > 180.0 {
                    d -= 360.0;
                }
                while d < -180.0 {
                    d += 360.0;
                }
                x.rotation[0] = (x.rotation[0] + d * l.weight.clamp(0.0, 1.0)).rem_euclid(360.0);
            }
        }
    }
    // lights
    if let Some(s) = e.cinematic.sequences.get(&name) {
        let refs: Vec<EntityRef> = s.lights.iter().map(|l| l.entity.clone()).collect();
        let lids: Vec<Option<u32>> = refs.iter().map(|r| entity_place(e, r).map(|p| p.0)).collect();
        let mut c = e.scripts.ctx.borrow_mut();
        for (l, id) in frame.lights.iter().zip(lids) {
            let Some(id) = id else { continue };
            let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { continue };
            let light = x.light.get_or_insert_with(Default::default);
            if let Some(col) = &l.color {
                light.color = col.clone();
            }
            if let Some(b) = l.brightness {
                light.brightness = b.clamp(0.0, 10_000.0);
            }
            if let Some(r) = l.range {
                light.range = r.clamp(0.1, 1000.0);
            }
        }
    }
    set_env(e, &frame.environment);
    e.scripts.ctx.borrow_mut().cutscene_playing = true;
    if let Some(p) = e.cinematic.play.as_mut() {
        p.t = frame.t;
    }
    e.cinematic.last = Some(frame);
    overlay::update(e);
    e.cinematic.overlay_up = true;
}

/// Each simulated frame (engine.rs).
pub fn tick(e: &mut Engine, dt: f32) {
    if e.cinematic.play.is_none() {
        if e.cinematic.overlay_up {
            overlay::clear(e);
            e.cinematic.overlay_up = false;
        }
        return;
    }
    // skip: the skip_cutscene action (Enter, pad east), on a fresh press
    let held = e.input_map.now.contains_key("skip_cutscene");
    let fresh = held && !e.cinematic.play.as_ref().is_some_and(|p| p.skip_held);
    if let Some(p) = e.cinematic.play.as_mut() {
        p.skip_held = held;
    }
    if fresh {
        skip(e);
        return;
    }
    let (name, t0, rate, playing, looping) = {
        let p = e.cinematic.play.as_ref().unwrap();
        (p.name.clone(), p.t, p.rate, p.playing, p.looping)
    };
    let Some(s) = e.cinematic.sequences.get(&name).cloned() else {
        stop(e, false, false);
        return;
    };
    if !playing {
        apply(e, t0);
        return;
    }
    let mut t1 = t0 + dt * rate;
    if rate >= 0.0 {
        fire(e, &s, t0, t1.min(s.duration));
    }
    if t1 >= s.duration || t1 < 0.0 {
        if looping {
            t1 = if rate >= 0.0 { t1 - s.duration } else { t1 + s.duration };
            if let Some(p) = e.cinematic.play.as_mut() {
                p.spoken.clear();
            }
            if rate >= 0.0 {
                fire(e, &s, -1e-4, t1);
            }
        } else {
            apply(e, t1.clamp(0.0, s.duration));
            stop(e, false, true);
            return;
        }
    }
    if rate < 0.0
        && let Some(p) = e.cinematic.play.as_mut() {
            // running backwards: lines after the playhead may start again later
            p.spoken.retain(|id| s.line(id).is_some_and(|l| l.start < t1));
        }
    apply(e, t1);
}

/// Jump to a time (scrub). Nothing fires; lines after the new time may start again.
pub fn seek(e: &mut Engine, t: f32) -> Result<f32, String> {
    let name = e.cinematic.play.as_ref().map(|p| p.name.clone()).ok_or("no cutscene is playing (cutscene_play first, or cutscene_preview)")?;
    let dur = e.cinematic.get(&name)?.duration;
    let t = t.clamp(0.0, dur);
    let lines: Vec<(String, f32)> = e.cinematic.get(&name)?.dialogue.iter().map(|l| (l.id.clone(), l.start)).collect();
    if let Some(p) = e.cinematic.play.as_mut() {
        p.spoken = lines.into_iter().filter(|(_, s)| *s < t - 1e-4).map(|(id, _)| id).collect();
    }
    apply(e, t);
    Ok(t)
}

/// The cutscene's state for agents.
pub fn state(e: &Engine) -> Value {
    let c = &e.cinematic;
    let Some(p) = &c.play else {
        return json!({"playing": false, "active": false, "cutscenes": c.list()});
    };
    let dur = c.sequences.get(&p.name).map(|s| s.duration).unwrap_or(0.0);
    let f = c.last.as_ref();
    let mut v = json!({
        "active": true,
        "playing": p.playing,
        "name": p.name,
        "t": p.t,
        "duration": dur,
        "rate": p.rate,
        "loop": p.looping,
        "actor_ids": p.actor_ids,
    });
    if let Some(f) = f {
        let fj = serde_json::to_value(f).unwrap_or(Value::Null);
        for k in ["frame", "active_camera", "camera", "transition", "fade", "lights", "environment", "weather", "music", "marker"] {
            if let Some(x) = fj.get(k) {
                v[k] = x.clone();
            }
        }
        v["dof"] = match &f.camera {
            Some(cam) => json!({"aperture": cam.aperture, "focus_distance": cam.focus_distance, "near": cam.dof_near, "far": cam.dof_far, "rendered": false, "note": "the renderer has no depth-of-field pass yet; these are the lens values to use when it does"}),
            None => Value::Null,
        };
        v["subtitle"] = match f.subtitles.first() {
            Some(s) => json!({"speaker": s.speaker, "text": s.text(), "line": s.line}),
            None => Value::Null,
        };
        v["subtitles"] = json!(f.subtitles);
        v["actors"] = json!(f.actors.iter().enumerate().map(|(i, a)| {
            let mut aj = serde_json::to_value(a).unwrap_or(Value::Null);
            aj["id"] = json!(p.actor_ids.get(i).copied().flatten());
            aj["visemes"] = json!(phonemes::VISEMES.iter().zip(a.visemes.iter()).filter(|(_, w)| **w > 0.01).map(|(n, w)| (n.to_string(), (*w * 1000.0).round() / 1000.0)).collect::<BTreeMap<String, f32>>());
            aj
        }).collect::<Vec<_>>());
    }
    v
}

/// The face of an actor now (for the facial rig): viseme weights in `phonemes::VISEMES` order and expression
/// weights. None when no cutscene drives that entity.
#[allow(dead_code)] // for the facial-rig work to call
pub fn facial_weights(e: &Engine, entity: u32) -> Option<([f32; 15], BTreeMap<String, f32>)> {
    let p = e.cinematic.play.as_ref()?;
    let i = p.actor_ids.iter().position(|x| *x == Some(entity))?;
    let a = e.cinematic.last.as_ref()?.actors.get(i)?;
    Some((a.visemes, a.expressions.clone()))
}

/// Scenes carry the cutscenes held in memory.
pub fn save_scene(e: &Engine) -> Value {
    if e.cinematic.sequences.is_empty() {
        return Value::Null;
    }
    json!(e.cinematic.sequences)
}

pub fn load_scene(e: &mut Engine, v: &Value) -> Result<(), String> {
    if v.is_null() {
        return Ok(());
    }
    let m: BTreeMap<String, Sequence> = serde_json::from_value(v.clone()).map_err(|er| format!("cinematics: {er}"))?;
    for (k, mut s) in m {
        s.name = k.clone();
        s.sort();
        s.check().map_err(|er| format!("cinematics.{k}: {er}"))?;
        e.cinematic.sequences.insert(k, s);
    }
    Ok(())
}

/// Console: `cutscene play <name>`, `cutscene stop`, `cutscene pause`, `cutscene skip`, `cutscene list`.
pub fn console(e: &mut Engine, args: &[&str]) -> Result<String, String> {
    match args.first().copied().unwrap_or("list") {
        "play" => {
            let name = args.get(1).ok_or("cutscene play <name>")?;
            play(e, name, 0.0, 1.0, false, false).map(|_| format!("playing cutscene {name}"))
        }
        "stop" => Ok(stop(e, false, false).map(|n| format!("stopped {n}")).unwrap_or("no cutscene is playing".into())),
        "skip" => {
            skip(e);
            Ok("skipped".into())
        }
        "pause" => match e.cinematic.play.as_mut() {
            Some(p) => {
                p.playing = !p.playing;
                Ok(if p.playing { "resumed".into() } else { "paused".into() })
            }
            None => Err("no cutscene is playing".into()),
        },
        "list" => Ok(e.cinematic.list().join(", ")),
        other => Err(format!("unknown cutscene command '{other}' (play, stop, pause, skip, list)")),
    }
}
