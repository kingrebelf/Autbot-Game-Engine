//! Agent tools of the sequencer and the voice director (registered in tools.rs).

use super::timeline::*;
use super::voice::{self, VoiceProfile};
use super::{entity_place, Cinematic, VISEME_FPS};
use crate::engine::Engine;
use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
use serde_json::{json, Value};

fn name_of(p: &Value) -> Result<String, String> {
    let n = p["name"].as_str().ok_or("name required")?.to_string();
    check_name(&n)?;
    Ok(n)
}

/// The sequence a dialogue tool works on: `sequence`, else the cutscene playing.
fn seq_of(e: &Engine, p: &Value) -> Result<String, String> {
    match p["sequence"].as_str() {
        Some(s) => Ok(s.to_string()),
        None => e.cinematic.play.as_ref().map(|p| p.name.clone()).ok_or("sequence required (no cutscene is playing)".into()),
    }
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("{what}: {e}"))
}

fn entity_ref(v: &Value) -> Result<EntityRef, String> {
    match v {
        Value::Number(n) => n.as_u64().map(|i| EntityRef::Id(i as u32)).ok_or("entity id must be a whole number".into()),
        Value::String(s) => Ok(EntityRef::Name(s.clone())),
        _ => Err("entity must be an id or a name".into()),
    }
}

fn summary(s: &Sequence) -> Value {
    json!({
        "name": s.name, "duration": s.duration, "fps": s.fps, "letterbox": s.letterbox,
        "cameras": s.cameras.iter().map(|c| json!({"name": c.name, "keys": c.keys.len()})).collect::<Vec<_>>(),
        "cuts": s.cuts.len(), "actors": s.actors.len(), "dialogue": s.dialogue.len(), "lights": s.lights.len(),
        "environment": s.environment.len(), "music": s.music.len(), "sfx": s.sfx.len(), "events": s.events.len(), "markers": s.markers.len(),
    })
}

fn validate_in(e: &Engine, s: &Sequence) -> Vec<Issue> {
    let exists = |r: &EntityRef| entity_place(e, r).is_some();
    let ground = |x: f32, z: f32| Some(e.ground(x, z));
    let pos = |r: &EntityRef| entity_place(e, r).map(|p| p.1);
    let y0 = s.ground_anchor.map(|a| e.ground(a[0], a[1])).unwrap_or(0.0);
    validate(s, y0, &exists, &ground, &pos)
}

/// Pose of an emotion for generated facial animation (expression weights at full intensity).
pub fn emotion_pose(emotion: &str) -> Vec<(&'static str, f32)> {
    match emotion {
        "happy" => vec![("smile", 0.7), ("cheek_raise", 0.5)],
        "sad" => vec![("frown", 0.6), ("brow_inner_up", 0.6)],
        "angry" => vec![("brow_down", 0.8), ("jaw_clench", 0.4), ("sneer", 0.3)],
        "afraid" => vec![("eyes_wide", 0.8), ("brow_raise", 0.7)],
        "tender" => vec![("smile", 0.35), ("eyes_narrow", 0.2)],
        "sarcastic" => vec![("smile_left", 0.5), ("brow_raise", 0.4)],
        "tired" => vec![("eyes_narrow", 0.5), ("eyelids_droop", 0.6)],
        "excited" => vec![("smile", 0.8), ("brow_raise", 0.4)],
        "surprised" => vec![("brow_raise", 0.9), ("eyes_wide", 0.8), ("jaw_open", 0.3)],
        "stern" => vec![("brow_down", 0.5), ("jaw_clench", 0.3)],
        "warm" => vec![("smile", 0.4)],
        "worried" => vec![("brow_inner_up", 0.6), ("frown", 0.3)],
        "amused" => vec![("smile", 0.6), ("smile_left", 0.2)],
        _ => vec![],
    }
}

/// Write viseme curves and basic expression keys (emotion pose, blinks) for a line into its actor's track.
pub fn facial_for_line(c: &mut Cinematic, seq: &str, id: &str) -> Result<Value, String> {
    let line = c.get(seq)?.line(id).cloned().ok_or(format!("no line '{id}'"))?;
    let r = c.render(&line)?;
    let profile = c.voice(line.voice_name());
    let s = c.get(seq)?;
    let ai = match s.actors.iter().position(|a| a.speaker.eq_ignore_ascii_case(&line.speaker)) {
        Some(i) => i,
        None => {
            s.actors.push(ActorTrack { entity: EntityRef::Name(line.speaker.clone()), speaker: line.speaker.clone(), ..Default::default() });
            s.actors.len() - 1
        }
    };
    let (start, end) = (line.start, line.start + r.perf.duration);
    let frames = r.perf.visemes(VISEME_FPS);
    let a = &mut s.actors[ai];
    a.visemes.retain(|v| v.line != id);
    a.visemes.push(VisemeClip { line: id.into(), start, fps: VISEME_FPS, frames: frames.clone() });
    a.visemes.sort_by(|x, y| x.start.total_cmp(&y.start));
    // expressions: ease into the emotion's pose, hold it through the line, ease out; blink now and then
    let emo = if line.direction.emotion == "neutral" { profile.emotional_baseline.clone() } else { line.direction.emotion.clone() };
    let k = if line.direction.emotion == "neutral" { profile.baseline_intensity } else { line.direction.intensity };
    a.expressions.retain(|x| x.t < start - 0.3 || x.t > end + 0.5);
    let pose: std::collections::BTreeMap<String, f32> = emotion_pose(&emo).into_iter().map(|(n, w)| (n.to_string(), (w * k.clamp(0.0, 1.0) * 1000.0).round() / 1000.0)).collect();
    let zero: std::collections::BTreeMap<String, f32> = pose.keys().map(|n| (n.clone(), 0.0)).collect();
    if !pose.is_empty() {
        a.expressions.push(ExprKey { t: (start - 0.25).max(0.0), weights: zero.clone() });
        a.expressions.push(ExprKey { t: start + 0.15, weights: pose.clone() });
        a.expressions.push(ExprKey { t: end, weights: pose.clone() });
        a.expressions.push(ExprKey { t: end + 0.4, weights: zero });
    }
    let mut rng = super::synth::Rng::new(voice::hash(&[id, "blink"]));
    let mut t = start + 0.4 + rng.unit() * 0.8;
    let mut blinks = 0;
    while t < end - 0.1 {
        for (dt, w) in [(-0.06, 0.0), (0.0, 1.0), (0.09, 0.0)] {
            let mut weights = pose.clone();
            weights.insert("blink".into(), w);
            a.expressions.push(ExprKey { t: t + dt, weights });
        }
        blinks += 1;
        t += 2.6 + rng.unit() * 2.4;
    }
    a.expressions.sort_by(|x, y| x.t.total_cmp(&y.t));
    let entity = a.entity.clone();
    c.save(seq)?;
    let mut counts = [0usize; 15];
    for f in &frames {
        let best = (0..15).max_by(|x, y| f[*x].total_cmp(&f[*y])).unwrap_or(0);
        counts[best] += 1;
    }
    Ok(json!({"line": id, "actor": entity, "start": start, "frames": frames.len(), "fps": VISEME_FPS, "expression": emo, "pose": pose, "blinks": blinks,
        "viseme_share": super::phonemes::VISEMES.iter().zip(counts).filter(|(_, n)| *n > 0).map(|(v, n)| (v.to_string(), (n as f32 / frames.len().max(1) as f32 * 100.0).round() / 100.0)).collect::<std::collections::BTreeMap<_, _>>()}))
}

fn line_report(c: &mut Cinematic, seq: &str, id: &str) -> Result<Value, String> {
    let line = c.get(seq)?.line(id).cloned().ok_or(format!("no line '{id}' in '{seq}'"))?;
    let r = c.render(&line)?;
    let (lo, hi) = r.perf.pitch_range();
    let vis = r.perf.visemes(VISEME_FPS);
    let mut seq_v: Vec<(&str, usize)> = vec![];
    for f in &vis {
        let best = super::phonemes::VISEMES[(0..15).max_by(|x, y| f[*x].total_cmp(&f[*y])).unwrap_or(0)];
        match seq_v.last_mut() {
            Some(l) if l.0 == best => l.1 += 1,
            _ => seq_v.push((best, 1)),
        }
    }
    let peak = r.audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = (r.audio.iter().map(|s| s * s).sum::<f32>() / r.audio.len().max(1) as f32).sqrt();
    Ok(json!({
        "line": id, "speaker": line.speaker, "text": line.text, "voice": r.perf.voice, "take": line.take, "source": r.perf.source,
        "start": line.start, "duration": (r.perf.duration * 1000.0).round() / 1000.0,
        "emotion": line.direction.emotion, "intensity": line.direction.intensity,
        "words": r.perf.words,
        "phonemes": r.perf.phonemes.iter().map(|p| format!("{} {:.3}-{:.3}", p.p, p.start, p.end)).collect::<Vec<_>>(),
        "pitch_hz": {"min": if lo.is_finite() { (lo * 10.0).round() / 10.0 } else { 0.0 }, "max": (hi * 10.0).round() / 10.0},
        "visemes": seq_v.iter().map(|(v, n)| format!("{v}x{n}")).collect::<Vec<_>>().join(" "),
        "audio": {"samples": r.audio.len(), "sample_rate": super::synth::RATE, "seconds": r.audio.len() as f32 / super::synth::RATE as f32, "peak": (peak * 1000.0).round() / 1000.0, "rms": (rms * 10000.0).round() / 10000.0},
    }))
}

pub fn tools() -> Vec<Tool> {
    vec![
        // ------------------------------------------------------------ sequences
        Tool::new("cutscene_create", "cinematics", "Create an empty cutscene (a sequence) and save it as cinematics/<name>.json. Add tracks and keys with cutscene_add_track / cutscene_add_key, or write the whole JSON with cutscene_set, or build one from a shot list with create_cutscene.")
            .param(string("name", "Name: letters, digits, '_' or '-'.").req())
            .param(num("duration", "Seconds.").range(0.1, 3600.0).req())
            .param(num("fps", "Frames per second (default 24).").range(1.0, 240.0))
            .param(num("letterbox", "Letterbox aspect ratio, e.g. 2.39; 0 = none.").range(0.0, 4.0))
            .returns("{name, duration, fps, path}")
            .run(|e, p| {
                let name = name_of(p)?;
                let mut s = Sequence::new(&name, p["duration"].as_f64().unwrap_or(10.0) as f32, p["fps"].as_f64().unwrap_or(24.0) as f32);
                s.letterbox = p["letterbox"].as_f64().unwrap_or(0.0) as f32;
                e.cinematic.put(s)?;
                Ok(json!({"name": name, "duration": p["duration"], "fps": p["fps"].as_f64().unwrap_or(24.0), "path": format!("cinematics/{name}.json")}))
            }),
        Tool::new("cutscene_get", "cinematics", "A cutscene's whole sequence as JSON (the format of cinematics/<name>.json), or with summary: true just its tracks and counts.")
            .param(string("name", "Cutscene name.").req())
            .param(boolean("summary", "Only the tracks and counts."))
            .returns("sequence | {name, duration, cameras, cuts, actors, dialogue...}")
            .run(|e, p| {
                let s = e.cinematic.get(&name_of(p)?)?;
                Ok(if p["summary"].as_bool() == Some(true) { summary(s) } else { serde_json::to_value(&*s).map_err(|er| er.to_string())? })
            }),
        Tool::new("cutscene_list", "cinematics", "Every cutscene (in memory and in cinematics/), with its length and track counts, and the one playing.")
            .returns("{cutscenes: [{name, duration, ...}], playing}")
            .run(|e, _| {
                let names = e.cinematic.list();
                let mut out = vec![];
                for n in names {
                    if let Ok(s) = e.cinematic.get(&n) {
                        out.push(summary(s));
                    }
                }
                Ok(json!({"cutscenes": out, "playing": e.cinematic.play.as_ref().map(|p| p.name.clone())}))
            }),
        Tool::new("cutscene_delete", "cinematics", "Delete a cutscene (from memory and cinematics/).")
            .param(string("name", "Cutscene name.").req())
            .returns("{deleted}")
            .run(|e, p| Ok(json!({"deleted": e.cinematic.delete(&name_of(p)?)?}))),
        Tool::new("cutscene_set", "cinematics", "Replace a cutscene with a whole sequence object (see docs/CINEMATICS.md for the format). Dialogue lines that have no timing yet are timed by the voice director.")
            .param(string("name", "Cutscene name.").req())
            .param(obj("sequence", "The sequence: {duration, fps, letterbox, cameras, cuts, actors, dialogue, lights, environment, music, sfx, events, markers}.").req())
            .returns("{name, timed_lines, issues}")
            .run(|e, p| {
                let name = name_of(p)?;
                let mut s: Sequence = parse(&p["sequence"], "sequence")?;
                s.name = name.clone();
                e.cinematic.put(s)?;
                let untimed: Vec<String> = e.cinematic.get(&name)?.dialogue.iter().filter(|l| l.duration <= 0.0 || l.words.is_empty()).map(|l| l.id.clone()).collect();
                for id in &untimed {
                    e.cinematic.realign(&name, id, false)?;
                }
                e.cinematic.save(&name)?;
                let issues = validate_in(e, e.cinematic.sequences.get(&name).unwrap());
                Ok(json!({"name": name, "timed_lines": untimed, "issues": issues}))
            }),
        Tool::new("cutscene_add_track", "cinematics", "Add a track: a camera {name, ease?, follow?: {entity, offset}, look_at_entity?: {entity, offset}, handheld?: 0..1}, an actor {entity, speaker?, spawn?}, or a light {entity}. The cut, dialogue, environment, music, sfx, event and marker tracks always exist (add keys to them directly).")
            .param(string("name", "Cutscene name.").req())
            .param(string("kind", "camera, actor or light.").choices(&["camera", "actor", "light"]).req())
            .param(obj("track", "The track's fields (see the description).").req())
            .returns("{name, kind, tracks}")
            .run(|e, p| {
                let name = name_of(p)?;
                let kind = p["kind"].as_str().unwrap_or("");
                let s = e.cinematic.get(&name)?;
                let n = match kind {
                    "camera" => {
                        let t: CameraTrack = parse(&p["track"], "camera track")?;
                        if t.name.is_empty() || s.camera(&t.name).is_some() {
                            return Err(format!("camera name '{}' is empty or already used", t.name));
                        }
                        s.cameras.push(t);
                        s.cameras.len()
                    }
                    "actor" => {
                        let t: ActorTrack = parse(&p["track"], "actor track")?;
                        if s.actors.iter().any(|a| a.entity == t.entity) {
                            return Err(format!("entity {} already has an actor track", t.entity));
                        }
                        s.actors.push(t);
                        s.actors.len()
                    }
                    _ => {
                        let t: LightTrack = parse(&p["track"], "light track")?;
                        s.lights.push(t);
                        s.lights.len()
                    }
                };
                e.cinematic.save(&name)?;
                Ok(json!({"name": name, "kind": kind, "tracks": n}))
            }),
        Tool::new("cutscene_add_key", "cinematics", "Add a key to a track. kind camera (target: camera name; key {t, position, look_at | yaw/pitch, roll, focal_mm, sensor_mm, aperture, focus_distance, ease}), cut ({t, camera, transition: cut|dissolve|fade_to_black|whip, duration}), actor (target: entity id or name; channel transform {t, position, rotation} | animation {t, clip, speed, once, blend} | look_at {t, entity | point, weight} | expression {t, weights: {smile: 0.6}}), light (target: entity; {t, color, brightness, range}), environment ({t, values: {time_of_day, fog_density, cloud_cover, rain, snow, wind}, weather}), music ({t, action: cue|stop|intensity, cue, intensity, fade}), sfx ({t, sound, position, volume}), event ({t, kind: emit|command, name, data}), marker ({t, name}). Keys may come in any order.")
            .param(string("name", "Cutscene name.").req())
            .param(string("kind", "Track kind.").choices(&["camera", "cut", "actor", "light", "environment", "music", "sfx", "event", "marker"]).req())
            .param(any("target", "The camera name, or the actor's / light's entity (id or name)."))
            .param(string("channel", "For actor keys: transform, animation, look_at or expression.").choices(&["transform", "animation", "look_at", "expression"]))
            .param(obj("key", "The key (see the description).").req())
            .returns("{name, kind, keys}")
            .run(|e, p| {
                let name = name_of(p)?;
                let kind = p["kind"].as_str().unwrap_or("").to_string();
                let key = &p["key"];
                let target = p.get("target").cloned().unwrap_or(Value::Null);
                let s = e.cinematic.get(&name)?;
                let n = match kind.as_str() {
                    "camera" => {
                        let cam = target.as_str().ok_or("target: the camera's name")?;
                        let names: Vec<String> = s.cameras.iter().map(|c| c.name.clone()).collect();
                        let c = s.cameras.iter_mut().find(|c| c.name == cam).ok_or(format!("no camera '{cam}' (cameras: {})", names.join(", ")))?;
                        c.keys.push(parse(key, "camera key")?);
                        c.keys.len()
                    }
                    "cut" => {
                        s.cuts.push(parse(key, "cut")?);
                        s.cuts.len()
                    }
                    "actor" => {
                        let r = entity_ref(&target)?;
                        let a = match s.actors.iter().position(|a| a.entity == r) {
                            Some(i) => &mut s.actors[i],
                            None => {
                                s.actors.push(ActorTrack { entity: r, ..Default::default() });
                                s.actors.last_mut().unwrap()
                            }
                        };
                        match p["channel"].as_str().unwrap_or("transform") {
                            "transform" => {
                                a.transform.push(parse(key, "transform key")?);
                                a.transform.len()
                            }
                            "animation" => {
                                a.animations.push(parse(key, "animation key")?);
                                a.animations.len()
                            }
                            "look_at" => {
                                a.look_at.push(parse(key, "look_at key")?);
                                a.look_at.len()
                            }
                            _ => {
                                a.expressions.push(parse(key, "expression key")?);
                                a.expressions.len()
                            }
                        }
                    }
                    "light" => {
                        let r = entity_ref(&target)?;
                        let l = match s.lights.iter().position(|l| l.entity == r) {
                            Some(i) => &mut s.lights[i],
                            None => {
                                s.lights.push(LightTrack { entity: r, ..Default::default() });
                                s.lights.last_mut().unwrap()
                            }
                        };
                        l.keys.push(parse(key, "light key")?);
                        l.keys.len()
                    }
                    "environment" => {
                        s.environment.push(parse(key, "environment key")?);
                        s.environment.len()
                    }
                    "music" => {
                        s.music.push(parse(key, "music key")?);
                        s.music.len()
                    }
                    "sfx" => {
                        s.sfx.push(parse(key, "sfx key")?);
                        s.sfx.len()
                    }
                    "event" => {
                        s.events.push(parse(key, "event key")?);
                        s.events.len()
                    }
                    _ => {
                        s.markers.push(parse(key, "marker")?);
                        s.markers.len()
                    }
                };
                s.sort();
                let t = key["t"].as_f64().unwrap_or(0.0) as f32;
                let warn = if t > s.duration { Some(format!("the key at {t}s is after the end ({}s); lengthen the cutscene or move the key", s.duration)) } else { None };
                e.cinematic.save(&name)?;
                Ok(json!({"name": name, "kind": kind, "keys": n, "warning": warn}))
            }),
        Tool::new("cutscene_remove_key", "cinematics", "Remove a key: by its index in the (time-sorted) track, or the key nearest to t. Same kind / target / channel as cutscene_add_key.")
            .param(string("name", "Cutscene name.").req())
            .param(string("kind", "Track kind.").choices(&["camera", "cut", "actor", "light", "environment", "music", "sfx", "event", "marker"]).req())
            .param(any("target", "The camera name, or the actor's / light's entity."))
            .param(string("channel", "For actor keys: transform, animation, look_at or expression.").choices(&["transform", "animation", "look_at", "expression"]))
            .param(int("index", "Index of the key.").min(0.0))
            .param(num("t", "Remove the key nearest this time instead.").min(0.0))
            .returns("{name, removed_t, keys}")
            .run(|e, p| {
                let name = name_of(p)?;
                let kind = p["kind"].as_str().unwrap_or("").to_string();
                let target = p.get("target").cloned().unwrap_or(Value::Null);
                let s = e.cinematic.get(&name)?;
                fn pick(ts: &[f32], p: &Value) -> Result<usize, String> {
                    if ts.is_empty() {
                        return Err("the track has no keys".into());
                    }
                    if let Some(i) = p["index"].as_u64() {
                        let i = i as usize;
                        return if i < ts.len() { Ok(i) } else { Err(format!("index {i} out of range (0..{})", ts.len())) };
                    }
                    let t = p["t"].as_f64().ok_or("index or t required")? as f32;
                    Ok((0..ts.len()).min_by(|a, b| (ts[*a] - t).abs().total_cmp(&(ts[*b] - t).abs())).unwrap())
                }
                macro_rules! rm {
                    ($v:expr) => {{
                        let ts: Vec<f32> = $v.iter().map(|k| k.t).collect();
                        let i = pick(&ts, p)?;
                        let k = $v.remove(i);
                        (k.t, $v.len())
                    }};
                }
                let (t, left) = match kind.as_str() {
                    "camera" => {
                        let cam = target.as_str().ok_or("target: the camera's name")?;
                        let c = s.cameras.iter_mut().find(|c| c.name == cam).ok_or(format!("no camera '{cam}'"))?;
                        rm!(c.keys)
                    }
                    "cut" => rm!(s.cuts),
                    "actor" => {
                        let r = entity_ref(&target)?;
                        let a = s.actors.iter_mut().find(|a| a.entity == r).ok_or(format!("no actor track for {r}"))?;
                        match p["channel"].as_str().unwrap_or("transform") {
                            "transform" => rm!(a.transform),
                            "animation" => rm!(a.animations),
                            "look_at" => rm!(a.look_at),
                            _ => rm!(a.expressions),
                        }
                    }
                    "light" => {
                        let r = entity_ref(&target)?;
                        let l = s.lights.iter_mut().find(|l| l.entity == r).ok_or(format!("no light track for {r}"))?;
                        rm!(l.keys)
                    }
                    "environment" => rm!(s.environment),
                    "music" => rm!(s.music),
                    "sfx" => rm!(s.sfx),
                    "event" => rm!(s.events),
                    _ => rm!(s.markers),
                };
                e.cinematic.save(&name)?;
                Ok(json!({"name": name, "removed_t": t, "keys": left}))
            }),
        // ------------------------------------------------------------ playback
        Tool::new("cutscene_play", "cinematics", "Play a cutscene: it takes the camera (the player's view and controls come back when it ends), moves actors, changes lights and the environment, plays dialogue with subtitles, music cues and sounds, and raises cutscene_started, cutscene_line, cutscene_cut, cutscene_marker and cutscene_finished events. The player skips with Esc, Enter or pad east (action skip_cutscene). Use step to advance time deterministically.")
            .param(string("name", "Cutscene name.").req())
            .param(num("from", "Start time in seconds.").min(0.0))
            .param(num("rate", "Speed (1 = real time, 0.5 slow motion, negative backwards).").range(-8.0, 8.0))
            .param(boolean("loop", "Start again at the end."))
            .param(boolean("timeline", "Show the editor timeline strip (tracks, keys, cuts, playhead, current shot)."))
            .returns("{playing, duration, from, rate, loop}")
            .run(|e, p| {
                super::play(e, &name_of(p)?, p["from"].as_f64().unwrap_or(0.0) as f32, p["rate"].as_f64().unwrap_or(1.0) as f32, p["loop"].as_bool().unwrap_or(false), p["timeline"].as_bool().unwrap_or(false))
            }),
        Tool::new("cutscene_stop", "cinematics", "Stop the cutscene: the camera goes back to the player. With restore: true actors, lights and environment go back to how they were before it started.")
            .param(boolean("restore", "Put back what the cutscene moved and changed."))
            .returns("{stopped}")
            .run(|e, p| Ok(json!({"stopped": super::stop(e, p["restore"].as_bool().unwrap_or(false), false)}))),
        Tool::new("cutscene_pause", "cinematics", "Pause or resume the cutscene (it keeps the camera while paused). Without 'paused' it toggles.")
            .param(boolean("paused", "true pauses, false resumes."))
            .returns("{paused, t}")
            .run(|e, p| {
                let pl = e.cinematic.play.as_mut().ok_or("no cutscene is playing")?;
                pl.playing = match p["paused"].as_bool() {
                    Some(x) => !x,
                    None => !pl.playing,
                };
                Ok(json!({"paused": !pl.playing, "t": pl.t}))
            }),
        Tool::new("cutscene_seek", "cinematics", "Scrub the playing (or paused) cutscene to a time, or step whole frames (frames: 1 is the next frame at the sequence's fps). Nothing fires on a seek; dialogue after the new time plays again when reached.")
            .param(num("t", "Time in seconds.").min(0.0))
            .param(int("frames", "Step this many frames from the current time (negative goes back).").range(-100_000.0, 100_000.0))
            .returns("{t, frame}")
            .run(|e, p| {
                let pl = e.cinematic.play.as_ref().ok_or("no cutscene is playing (cutscene_play or cutscene_preview first)")?;
                let name = pl.name.clone();
                let cur = pl.t;
                let fps = e.cinematic.get(&name)?.fps;
                let t = match (p["t"].as_f64(), p["frames"].as_i64()) {
                    (Some(t), _) => t as f32,
                    (None, Some(n)) => ((cur * fps).round() + n as f32) / fps,
                    _ => return Err("t or frames required".into()),
                };
                let t = super::seek(e, t)?;
                Ok(json!({"t": t, "frame": (t * fps).round()}))
            }),
        Tool::new("cutscene_state", "cinematics", "What the cutscene shows now: time, frame, active camera and the evaluated camera (position, direction, focal length, field of view, aperture, focus distance and depth-of-field limits), the transition, fade, subtitle, each actor (position, animation, look-at, expression weights, viseme weights), lights, environment, music. Use it to check a cutscene without watching it.")
            .returns("{active, playing, name, t, duration, active_camera, camera, dof, subtitle, actors, ...}")
            .run(|e, _| Ok(super::state(e))),
        Tool::new("cutscene_preview", "cinematics", "Look at a cutscene without playing it: seek to t (or each of times) and take a screenshot from the cutscene camera, with letterbox and subtitles (and the timeline strip with timeline: true). Returns the images. The cutscene is left stopped afterwards unless it was already playing.")
            .param(string("name", "Cutscene name.").req())
            .param(num("t", "Time in seconds (default 0).").min(0.0))
            .param(arr("times", "Several times; one image each."))
            .param(string("path", "Image path (.png/.jpg); with several times _<i> is added before the extension."))
            .param(int("width", "Pixels (default 1280).").range(64.0, 7680.0))
            .param(int("height", "Pixels (default 720).").range(64.0, 4320.0))
            .param(boolean("timeline", "Draw the editor timeline strip."))
            .images()
            .returns("{images: [{t, path, camera, subtitle}]}")
            .run(|e, p| {
                let name = name_of(p)?;
                let times: Vec<f32> = match p["times"].as_array() {
                    Some(a) => a.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect(),
                    None => vec![p["t"].as_f64().unwrap_or(0.0) as f32],
                };
                if times.is_empty() || times.len() > 32 {
                    return Err("times: 1 to 32 numbers".into());
                }
                let was = e.cinematic.play.as_ref().map(|p| (p.name.clone(), p.t, p.playing));
                let ours = was.as_ref().map(|w| w.0 != name).unwrap_or(true);
                if ours {
                    super::play(e, &name, 0.0, 1.0, false, false)?;
                }
                if let Some(pl) = e.cinematic.play.as_mut() {
                    pl.playing = false;
                    pl.timeline = p["timeline"].as_bool().unwrap_or(false);
                }
                let mut images = vec![];
                for (i, t) in times.iter().enumerate() {
                    let t = super::seek(e, *t)?;
                    let mut sp = json!({"width": p["width"].as_u64().unwrap_or(1280), "height": p["height"].as_u64().unwrap_or(720)});
                    if let Some(path) = p["path"].as_str() {
                        let path = if times.len() > 1 {
                            match path.rsplit_once('.') {
                                Some((a, b)) => format!("{a}_{i}.{b}"),
                                None => format!("{path}_{i}.png"),
                            }
                        } else {
                            path.to_string()
                        };
                        sp["path"] = json!(path);
                    }
                    let r = crate::tools::call(e, "screenshot", &sp).map_err(|er| er.message)?;
                    let st = super::state(e);
                    images.push(json!({"t": t, "path": r["path"], "camera": st["camera"], "subtitle": st["subtitle"], "fade": st["fade"]}));
                }
                if ours {
                    super::stop(e, true, false);
                } else if let (Some((_, t, playing)), Some(pl)) = (was, e.cinematic.play.as_mut()) {
                    pl.playing = playing;
                    pl.t = t;
                }
                Ok(json!({"images": images, "path": images.first().map(|i| i["path"].clone())}))
            }),
        Tool::new("cutscene_validate", "cinematics", "Check a cutscene against the world: missing entities, keys outside its length, cuts to cameras that do not exist, a speaker with overlapping lines, cameras below the terrain, untimed dialogue, bad colours, weather or settings. With fix: true untimed lines are timed first.")
            .param(string("name", "Cutscene name.").req())
            .param(boolean("fix", "Time untimed dialogue lines first."))
            .returns("{ok, errors, warnings, issues: [{level, track, message}]}")
            .run(|e, p| {
                let name = name_of(p)?;
                let mut fixed = vec![];
                if p["fix"].as_bool() == Some(true) {
                    let ids: Vec<String> = e.cinematic.get(&name)?.dialogue.iter().filter(|l| l.duration <= 0.0).map(|l| l.id.clone()).collect();
                    for id in ids {
                        e.cinematic.realign(&name, &id, false)?;
                        fixed.push(id);
                    }
                    e.cinematic.save(&name)?;
                }
                let s = e.cinematic.get(&name)?.clone();
                let issues = validate_in(e, &s);
                let errors = issues.iter().filter(|i| i.level == "error").count();
                Ok(json!({"ok": errors == 0, "errors": errors, "warnings": issues.len() - errors, "issues": issues, "timed": fixed}))
            }),
        Tool::new("create_cutscene", "cinematics", "Build a cutscene from a shot list. Each shot: {framing: establishing|wide|medium|close_up|over_shoulder|two_shot|tracking, subject: entity id or name, other?: entity (who the subject faces; over_shoulder looks over other's shoulder at subject), line?: {speaker, text, emotion?, intensity?, voice?}, duration?, transition?: cut|dissolve|fade_to_black|whip, focal_mm?}. Cameras are placed from where the characters stand (eyes on the upper third, room in front of the face, one side of the line between two people, in front of walls), each shot lasts as long as its line needs, dialogue is timed and lip-synced, letterbox 2.39.")
            .param(string("name", "Cutscene name (default 'shots')."))
            .param(arr("shots", "The shots (see the description).").req())
            .returns("{name, duration, shots, dialogue, issues}")
            .run(|e, p| {
                let name = p["name"].as_str().unwrap_or("shots").to_string();
                check_name(&name)?;
                let shots: Vec<super::shots::Shot> = parse(&p["shots"], "shots")?;
                let mut lens: std::collections::HashMap<String, f32> = Default::default();
                // time the lines first (the shot lengths follow them)
                for sh in &shots {
                    if let Some(l) = &sh.line {
                        let dl = DialogueLine { id: "probe".into(), speaker: l.speaker.clone(), text: l.text.clone(), voice: l.voice.clone(), direction: Direction { emotion: if l.emotion.is_empty() { "neutral".into() } else { l.emotion.clone() }, intensity: l.intensity.unwrap_or(0.5), ..Default::default() }, ..Default::default() };
                        let r = e.cinematic.render(&dl)?;
                        lens.insert(format!("{}\u{1}{}", l.speaker, l.text), r.perf.duration);
                    }
                }
                let locate = |r: &EntityRef| entity_place(e, r).map(|p| (p.1, p.2, p.3));
                let ground = |x: f32, z: f32| e.ground(x, z);
                let len = |l: &DialogueLine| lens.get(&format!("{}\u{1}{}", l.speaker, l.text)).copied().unwrap_or(2.0);
                let cast: Vec<u32> = shots.iter().flat_map(|s| [&s.subject, &s.other]).flatten().filter_map(|r| entity_place(e, r).map(|p| p.0)).collect();
                let sight = |a: [f32; 3], b: [f32; 3]| crate::agent::sight(e, a.into(), b.into(), &cast);
                let s = super::shots::build(&name, &shots, &locate, &ground, &len, &sight)?;
                e.cinematic.put(s)?;
                let ids: Vec<String> = e.cinematic.get(&name)?.dialogue.iter().map(|l| l.id.clone()).collect();
                for id in &ids {
                    e.cinematic.realign(&name, id, false)?;
                }
                e.cinematic.save(&name)?;
                let s = e.cinematic.get(&name)?.clone();
                let issues = validate_in(e, &s);
                Ok(json!({"name": name, "duration": s.duration, "shots": s.cuts.iter().map(|c| json!({"t": c.t, "camera": c.camera})).collect::<Vec<_>>(), "dialogue": s.dialogue.iter().map(|l| json!({"id": l.id, "speaker": l.speaker, "start": l.start, "duration": l.duration})).collect::<Vec<_>>(), "issues": issues}))
            }),
        // ------------------------------------------------------------ voices
        Tool::new("voice_profile_set", "voice", "Create or change a voice profile (saved as voices/<name>.json). Fields: apparent_age, timbre (feminine|masculine|neutral), pitch_base (Hz, 0 = from age and timbre), pitch_range (semitones), personality, texture {breathiness, roughness, nasality} (0..1), pace_wpm, emotional_baseline, baseline_intensity, stress_response {description, pace, pitch, range, energy, roughness}, relationships {name: text}, pronunciations {word: \"ARPABET\"}, notes. Fields not given keep their value.")
            .param(string("name", "Voice name (usually the character's).").req())
            .param(obj("profile", "The fields to set.").req())
            .returns("{name, profile, pitch_hz}")
            .run(|e, p| {
                let name = Cinematic::voice_id(p["name"].as_str().unwrap_or(""));
                let cur = e.cinematic.voice(&name);
                let mut v = serde_json::to_value(&cur).map_err(|er| er.to_string())?;
                for (k, val) in p["profile"].as_object().ok_or("profile must be an object")? {
                    if v.get(k).is_none() {
                        let keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                        let hint = crate::settings::suggest(k, keys.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                        return Err(format!("unknown profile field '{k}'{hint}"));
                    }
                    if val.is_object() && v[k].is_object() {
                        for (k2, v2) in val.as_object().unwrap() {
                            v[k][k2] = v2.clone();
                        }
                    } else {
                        v[k] = val.clone();
                    }
                }
                let mut prof: VoiceProfile = parse(&v, "profile")?;
                prof.name = name.clone();
                e.cinematic.put_voice(prof.clone())?;
                Ok(json!({"name": name, "profile": prof, "pitch_hz": prof.pitch_hz()}))
            }),
        Tool::new("voice_profile_get", "voice", "A voice profile (a default one if none is saved under that name, with exists: false).")
            .param(string("name", "Voice name.").req())
            .returns("{name, exists, profile, pitch_hz, emotions}")
            .run(|e, p| {
                let n = p["name"].as_str().unwrap_or("");
                let exists = e.cinematic.voice_exists(n);
                let v = e.cinematic.voice(n);
                Ok(json!({"name": v.name, "exists": exists, "profile": v, "pitch_hz": v.pitch_hz(), "emotions": voice::EMOTIONS}))
            }),
        Tool::new("voice_profile_list", "voice", "Every saved voice profile with its age, timbre, pitch and pace.")
            .returns("{voices: [{name, apparent_age, timbre, pitch_hz, pace_wpm, personality}]}")
            .run(|e, _| {
                let names = e.cinematic.list_voices();
                let mut out = vec![];
                for n in names {
                    let v = e.cinematic.voice(&n);
                    out.push(json!({"name": v.name, "apparent_age": v.apparent_age, "timbre": v.timbre, "pitch_hz": v.pitch_hz(), "pace_wpm": v.pace_wpm, "personality": v.personality}));
                }
                Ok(json!({"voices": out}))
            }),
        Tool::new("voice_profile_delete", "voice", "Delete a voice profile.")
            .param(string("name", "Voice name.").req())
            .returns("{deleted}")
            .run(|e, p| Ok(json!({"deleted": e.cinematic.delete_voice(p["name"].as_str().unwrap_or(""))}))),
        // ------------------------------------------------------------ dialogue
        Tool::new("dialogue_line_set", "voice", "Add or change a dialogue line of a cutscene. The voice director times it (words and phonemes from the text, the voice's pace and the direction), regenerates its lip sync and subtitles, and ripples the sequence: when an existing line gets longer or shorter, every later key, cut, line and event moves by the difference.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("id", "Line id (unique in the cutscene).").req())
            .param(string("speaker", "Who speaks (matches an actor track's speaker for lip sync)."))
            .param(string("text", "What they say."))
            .param(string("voice", "Voice profile (default: the speaker's name)."))
            .param(num("start", "Seconds from the start of the cutscene.").min(0.0))
            .param(string("after", "Start when this line ends (plus gap)."))
            .param(num("gap", "Seconds after 'after' (default 0.3; negative overlaps).").range(-10.0, 10.0))
            .param(string("audio", "A recorded take (.wav): words are aligned to it; \"\" goes back to the built-in voice."))
            .param(obj("direction", "Direction (see direct_performance)."))
            .param(boolean("ripple", "Move later keys by the change in length (default true)."))
            .returns("{line, start, duration, delta, rippled_keys, words}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                let id = p["id"].as_str().unwrap_or("").to_string();
                if id.is_empty() || id.len() > 64 {
                    return Err("id must be 1..64 characters".into());
                }
                let after_end = match p["after"].as_str() {
                    Some(a) => Some(e.cinematic.get(&seq)?.line(a).map(|l| l.end()).ok_or(format!("no line '{a}'"))?),
                    None => None,
                };
                let s = e.cinematic.get(&seq)?;
                let exists = s.line(&id).is_some();
                if !exists {
                    if p["text"].as_str().is_none_or(|t| t.trim().is_empty()) {
                        return Err(format!("line '{id}' is new: text is required"));
                    }
                    let start = s.dialogue.iter().map(|l| l.end()).fold(0.0f32, f32::max) + if s.dialogue.is_empty() { 0.5 } else { 0.3 };
                    s.dialogue.push(DialogueLine { id: id.clone(), speaker: p["speaker"].as_str().unwrap_or("Narrator").into(), start, ..Default::default() });
                }
                let l = s.dialogue.iter_mut().find(|l| l.id == id).unwrap();
                if let Some(x) = p["speaker"].as_str() {
                    l.speaker = x.into();
                }
                if let Some(x) = p["text"].as_str() {
                    l.text = x.into();
                }
                if let Some(x) = p["voice"].as_str() {
                    l.voice = x.into();
                }
                if let Some(x) = p["audio"].as_str() {
                    l.audio = x.into();
                }
                if let Some(d) = p.get("direction").filter(|d| d.is_object()) {
                    let mut cur = serde_json::to_value(&l.direction).map_err(|er| er.to_string())?;
                    for (k, v) in d.as_object().unwrap() {
                        cur[k] = v.clone();
                    }
                    l.direction = parse(&cur, "direction")?;
                }
                if let Some(x) = p["start"].as_f64() {
                    l.start = x as f32;
                } else if let Some(end) = after_end {
                    l.start = (end + p["gap"].as_f64().unwrap_or(0.3) as f32).max(0.0);
                }
                let (delta, moved) = e.cinematic.realign(&seq, &id, p["ripple"].as_bool().unwrap_or(true))?;
                e.cinematic.save(&seq)?;
                let l = e.cinematic.get(&seq)?.line(&id).cloned().unwrap();
                Ok(json!({"line": id, "start": l.start, "duration": l.duration, "delta": delta, "rippled_keys": moved, "words": l.words, "sequence_duration": e.cinematic.get(&seq)?.duration}))
            }),
        Tool::new("direct_performance", "voice", "Direct how a line is performed: emotion (neutral, happy, sad, angry, afraid, tender, sarcastic, tired, excited, surprised, stern, warm, worried, amused, whisper), intensity, emphasis [words], pauses [{after_word, seconds}], breaths [word indices], laughter [{after_word, seconds}], interruption {cut_at_word, overlap_previous}, pace, pitch (semitones). takes: N renders N seeded takes and reports each (select_take picks one). The line is re-timed and the sequence ripples.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("line", "Line id.").req())
            .param(string("emotion", "The emotion.").choices(voice::EMOTIONS))
            .param(num("intensity", "0..1.").range(0.0, 1.0))
            .param(arr("emphasis", "Words to stress."))
            .param(arr("pauses", "[{after_word, seconds}]."))
            .param(arr("breaths", "Word indices to breathe before."))
            .param(arr("laughter", "[{after_word, seconds}]."))
            .param(obj("interruption", "{cut_at_word: N (cut off after N words), overlap_previous: seconds}."))
            .param(num("pace", "Tempo multiplier.").range(0.25, 4.0))
            .param(num("pitch", "Semitones.").range(-12.0, 12.0))
            .param(int("takes", "Render this many takes (1..8) and report them.").range(1.0, 8.0))
            .returns("{line, direction, duration, delta, takes: [{take, duration, pitch_hz}]}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                let id = p["line"].as_str().unwrap_or("").to_string();
                let s = e.cinematic.get(&seq)?;
                let l = s.dialogue.iter_mut().find(|l| l.id == id).ok_or(format!("no line '{id}' in '{seq}'"))?;
                let mut d = serde_json::to_value(&l.direction).map_err(|er| er.to_string())?;
                for k in ["emotion", "intensity", "emphasis", "pauses", "breaths", "laughter", "interruption", "pace", "pitch"] {
                    if let Some(v) = p.get(k).filter(|v| !v.is_null()) {
                        d[k] = v.clone();
                    }
                }
                l.direction = parse(&d, "direction")?;
                // overlap with the previous line
                let overlap = l.direction.interruption.as_ref().map(|i| i.overlap_previous).unwrap_or(0.0);
                let (lstart, lid) = (l.start, l.id.clone());
                if overlap > 0.0
                    && let Some(prev) = s.dialogue.iter().filter(|x| x.id != lid && x.start < lstart).max_by(|a, b| a.start.total_cmp(&b.start)).map(|x| x.end()) {
                        let ns = (prev - overlap).max(0.0);
                        if let Some(l) = s.dialogue.iter_mut().find(|x| x.id == lid) {
                            l.start = ns;
                        }
                    }
                let line = s.line(&id).cloned().unwrap();
                let n = p["takes"].as_u64().unwrap_or(0) as u32;
                let mut takes = vec![];
                for k in 0..n {
                    let mut l2 = line.clone();
                    l2.take = k;
                    let r = e.cinematic.render(&l2)?;
                    let (lo, hi) = r.perf.pitch_range();
                    takes.push(json!({"take": k, "duration": r.perf.duration, "pitch_hz": [lo, hi], "selected": k == line.take}));
                }
                let (delta, moved) = e.cinematic.realign(&seq, &id, true)?;
                e.cinematic.save(&seq)?;
                let l = e.cinematic.get(&seq)?.line(&id).cloned().unwrap();
                Ok(json!({"line": id, "direction": l.direction, "start": l.start, "duration": l.duration, "delta": delta, "rippled_keys": moved, "takes": takes}))
            }),
        Tool::new("select_take", "voice", "Choose which seeded take of a line is used (takes differ a little in tempo, pitch and accents). The line is re-timed and the sequence ripples.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("line", "Line id.").req())
            .param(int("take", "Take number (0 = the plain reading).").range(0.0, 1000.0).req())
            .returns("{line, take, duration, delta}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                let id = p["line"].as_str().unwrap_or("").to_string();
                let s = e.cinematic.get(&seq)?;
                let l = s.dialogue.iter_mut().find(|l| l.id == id).ok_or(format!("no line '{id}'"))?;
                l.take = p["take"].as_u64().unwrap_or(0) as u32;
                let take = l.take;
                let (delta, moved) = e.cinematic.realign(&seq, &id, true)?;
                e.cinematic.save(&seq)?;
                let d = e.cinematic.get(&seq)?.line(&id).map(|l| l.duration);
                Ok(json!({"line": id, "take": take, "duration": d, "delta": delta, "rippled_keys": moved}))
            }),
        Tool::new("dialogue_preview", "voice", "A line as the voice director performs it: duration, words and phoneme timings, pitch range, the viseme sequence and audio levels. Plays it (at the speaker if it is placed) unless play: false.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("id", "Line id.").req())
            .param(boolean("play", "Play the audio (default true)."))
            .returns("{line, duration, words, phonemes, pitch_hz, visemes, audio}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                let id = p["id"].as_str().unwrap_or("").to_string();
                let mut rep = line_report(&mut e.cinematic, &seq, &id)?;
                if p["play"].as_bool().unwrap_or(true) {
                    let line = e.cinematic.get(&seq)?.line(&id).cloned().unwrap();
                    let r = e.cinematic.render(&line)?;
                    rep["played"] = json!(voice::play_line_audio(e, r.audio.clone(), &line.speaker, line.position, 10).is_some());
                }
                Ok(rep)
            }),
        Tool::new("generate_facial_animation", "voice", "Write a line's lip sync (viseme weight curves at 30 fps, from its phonemes with coarticulation) and basic expression curves (the emotion's pose easing in and out, blinks) into the speaking actor's track. The engine has no morph targets yet: the weights are in cutscene_state and the Rust API cinematic::facial_weights for a facial rig to bind.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("id", "Line id.").req())
            .returns("{line, actor, frames, fps, expression, pose, blinks, viseme_share}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                facial_for_line(&mut e.cinematic, &seq, p["id"].as_str().unwrap_or(""))
            }),
        Tool::new("export_dialogue_wav", "voice", "Write a line's audio (mono, 48 kHz, 16-bit) to a .wav file.")
            .param(string("sequence", "Cutscene (default: the one playing)."))
            .param(string("id", "Line id.").req())
            .param(string("path", "File ending in .wav.").req())
            .returns("{path, seconds, samples}")
            .run(|e, p| {
                let seq = seq_of(e, p)?;
                let path = crate::agent::check_path(p["path"].as_str().unwrap_or(""), Some(&["wav"]))?;
                let id = p["id"].as_str().unwrap_or("");
                let line = e.cinematic.get(&seq)?.line(id).cloned().ok_or(format!("no line '{id}'"))?;
                let r = e.cinematic.render(&line)?;
                voice::write_wav(&path, &r.audio)?;
                Ok(json!({"path": path.display().to_string(), "seconds": r.audio.len() as f32 / super::synth::RATE as f32, "samples": r.audio.len()}))
            }),
    ]
}
