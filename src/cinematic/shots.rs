//! Shot lists to sequences: standard framings (establishing, wide, medium, close_up, over_shoulder, two_shot,
//! tracking) placed from where the characters stand, with dialogue and cuts.

use super::timeline::*;
use serde::Deserialize;

pub const FRAMINGS: &[&str] = &["establishing", "wide", "medium", "close_up", "over_shoulder", "two_shot", "tracking"];

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct ShotLine {
    pub speaker: String,
    pub text: String,
    pub voice: String,
    pub emotion: String,
    pub intensity: Option<f32>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Shot {
    pub framing: String,
    pub subject: Option<EntityRef>,
    pub other: Option<EntityRef>,
    pub line: Option<ShotLine>,
    pub duration: Option<f32>,
    pub transition: Option<Transition>,
    pub transition_duration: Option<f32>,
    pub focal_mm: Option<f32>,
}

/// Where an entity stands: centre position, yaw in degrees, height in metres.
pub type Place = ([f32; 3], f32, f32);

fn flat(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, 0.0, a[2] / l]
}

fn ofs(p: [f32; 3], d: [f32; 3], k: f32) -> [f32; 3] {
    [p[0] + d[0] * k, p[1] + d[1] * k, p[2] + d[2] * k]
}

/// Build a sequence from shots. `locate` gives an entity's place, `ground` the ground height at (x, z),
/// `line_len` the spoken length of a dialogue line.
pub fn build(name: &str, shots: &[Shot], locate: &dyn Fn(&EntityRef) -> Option<Place>, ground: &dyn Fn(f32, f32) -> f32, line_len: &dyn Fn(&DialogueLine) -> f32) -> Result<Sequence, String> {
    if shots.is_empty() {
        return Err("shots is empty".into());
    }
    let mut seq = Sequence::new(name, 1.0, 24.0);
    seq.letterbox = 2.39;
    let mut t = 0.0f32;
    let mut actors: Vec<(EntityRef, String)> = vec![];
    for (i, sh) in shots.iter().enumerate() {
        if !FRAMINGS.contains(&sh.framing.as_str()) {
            return Err(format!("shot {i}: framing '{}' is not one of {}", sh.framing, FRAMINGS.join(", ")));
        }
        let subj_ref = sh.subject.clone().ok_or(format!("shot {i}: subject (an entity id or name) is required"))?;
        let (sp, syaw, sh_h) = locate(&subj_ref).ok_or(format!("shot {i}: entity {subj_ref} not found"))?;
        let other = match &sh.other {
            Some(o) => Some((o.clone(), locate(o).ok_or(format!("shot {i}: entity {o} not found"))?)),
            None => None,
        };
        if sh.framing == "over_shoulder" && other.is_none() {
            return Err(format!("shot {i}: over_shoulder needs 'other' (whose shoulder the camera looks over)"));
        }
        let head = |p: [f32; 3], h: f32| [p[0], p[1] + h * 0.42, p[2]];
        let s_head = head(sp, sh_h);
        let front = match &other {
            Some((_, (op, _, _))) => flat([op[0] - sp[0], 0.0, op[2] - sp[2]]),
            None => [syaw.to_radians().sin(), 0.0, -syaw.to_radians().cos()],
        };
        let right = [-front[2], 0.0, front[0]];
        let up = [0.0, 1.0, 0.0];
        // line first: the shot lasts as long as it needs to
        let mut line = None;
        if let Some(l) = &sh.line {
            if l.text.trim().is_empty() {
                return Err(format!("shot {i}: line.text is empty"));
            }
            let mut d = Direction::default();
            if !l.emotion.is_empty() {
                d.emotion = l.emotion.clone();
            }
            if let Some(k) = l.intensity {
                d.intensity = k.clamp(0.0, 1.0);
            }
            let speaker = if l.speaker.is_empty() { subj_ref.to_string() } else { l.speaker.clone() };
            let mut dl = DialogueLine { id: format!("line{}", seq.dialogue.len() + 1), speaker: speaker.clone(), text: l.text.clone(), voice: l.voice.clone(), start: t + 0.4, direction: d, ..Default::default() };
            dl.duration = line_len(&dl);
            if !actors.iter().any(|a| a.0 == subj_ref) && !l.speaker.is_empty() {
                actors.push((subj_ref.clone(), speaker));
            }
            line = Some(dl);
        }
        let dur = sh.duration.unwrap_or_else(|| line.as_ref().map(|l| (l.duration + 1.0).max(2.5)).unwrap_or(3.0)).clamp(0.5, 600.0);
        let cam_name = format!("shot{}_{}", i + 1, sh.framing);
        let mut cam = CameraTrack { name: cam_name.clone(), ease: Easing::EaseInOut, ..Default::default() };
        let mut k0 = CamKey { t, ..Default::default() };
        let mut k1 = CamKey { t: t + dur, ..Default::default() };
        let (pos, look, focal, ap, push) = match sh.framing.as_str() {
            "establishing" => {
                let mid = match &other {
                    Some((_, (op, _, oh))) => {
                        let oh2 = head(*op, *oh);
                        [(s_head[0] + oh2[0]) * 0.5, (s_head[1] + oh2[1]) * 0.5, (s_head[2] + oh2[2]) * 0.5]
                    }
                    None => s_head,
                };
                (ofs(ofs(ofs(mid, front, 22.0), right, 10.0), up, 9.0), mid, 24.0, 8.0, 0.12)
            }
            "wide" => (ofs(ofs(s_head, front, 7.0), right, 1.5), ofs(s_head, up, -0.3), 28.0, 5.6, 0.04),
            "medium" => (ofs(ofs(s_head, front, 2.6), right, 0.4), s_head, 40.0, 4.0, 0.05),
            "close_up" => (ofs(ofs(s_head, front, 1.4), right, 0.15), s_head, 85.0, 2.0, 0.04),
            "over_shoulder" => {
                let (_, (op, _, oh)) = other.as_ref().unwrap();
                let o_head = head(*op, *oh);
                let f_o = flat([sp[0] - op[0], 0.0, sp[2] - op[2]]);
                let r_o = [-f_o[2], 0.0, f_o[0]];
                (ofs(ofs(ofs(o_head, f_o, -0.9), r_o, 0.45), up, 0.12), s_head, 50.0, 2.8, 0.03)
            }
            "two_shot" => {
                let (op, oh) = other.as_ref().map(|(_, p)| (p.0, p.2)).unwrap_or((ofs(sp, right, 1.5), sh_h));
                let o_head = head(op, oh);
                let mid = [(s_head[0] + o_head[0]) * 0.5, (s_head[1] + o_head[1]) * 0.5, (s_head[2] + o_head[2]) * 0.5];
                let sep = ((op[0] - sp[0]).powi(2) + (op[2] - sp[2]).powi(2)).sqrt();
                let axis = flat([op[0] - sp[0], 0.0, op[2] - sp[2]]);
                let perp = [-axis[2], 0.0, axis[0]];
                (ofs(mid, perp, (sep * 1.4).max(3.5)), mid, 32.0, 4.0, 0.03)
            }
            _ => {
                // tracking: follow the subject from behind and to the side, aiming at its head
                cam.follow = Some(Tracking { entity: subj_ref.clone(), offset: [0.0; 3] });
                cam.look_at_entity = Some(Tracking { entity: subj_ref.clone(), offset: [0.0, sh_h * 0.42, 0.0] });
                let off = ofs(ofs(ofs([0.0; 3], front, -4.0), right, 1.5), up, 1.8);
                k0.position = off;
                k1.position = off;
                (off, [0.0; 3], 35.0, 4.0, 0.0)
            }
        };
        let focal = sh.focal_mm.unwrap_or(focal);
        if cam.follow.is_none() {
            let g = ground(pos[0], pos[2]);
            let pos = [pos[0], pos[1].max(g + 0.4), pos[2]];
            let end = [pos[0] + (look[0] - pos[0]) * push, pos[1] + (look[1] - pos[1]) * push, pos[2] + (look[2] - pos[2]) * push];
            k0.position = pos;
            k1.position = end;
            k0.look_at = Some(look);
            k1.look_at = Some(look);
        }
        for k in [&mut k0, &mut k1] {
            k.focal_mm = focal;
            k.aperture = ap;
        }
        cam.keys = vec![k0, k1];
        seq.cameras.push(cam);
        seq.cuts.push(Cut { t, camera: cam_name, transition: sh.transition.unwrap_or(Transition::Cut), duration: sh.transition_duration.unwrap_or(match sh.transition {
            Some(Transition::Cut) | None => 0.0,
            Some(Transition::Whip) => 0.35,
            _ => 0.8,
        }) });
        // the speaker looks at whoever they talk to during the shot
        if let (Some(l), Some((oref, _))) = (&line, &other) {
            let a = actor_track(&mut seq, &subj_ref, &l.speaker);
            a.look_at.push(LookKey { t, entity: Some(oref.clone()), point: None, weight: 1.0 });
        }
        if let Some(l) = line {
            let a = actor_track(&mut seq, &subj_ref, &l.speaker);
            if a.speaker.is_empty() {
                a.speaker = l.speaker.clone();
            }
            seq.dialogue.push(l);
        }
        t += dur;
    }
    seq.duration = t;
    seq.markers.push(Marker { t: 0.0, name: "start".into() });
    Ok(seq)
}

fn actor_track<'a>(seq: &'a mut Sequence, e: &EntityRef, speaker: &str) -> &'a mut ActorTrack {
    if let Some(i) = seq.actors.iter().position(|a| &a.entity == e) {
        return &mut seq.actors[i];
    }
    seq.actors.push(ActorTrack { entity: e.clone(), speaker: speaker.into(), ..Default::default() });
    seq.actors.last_mut().unwrap()
}
