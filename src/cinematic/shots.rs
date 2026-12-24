//! Shot lists to sequences: standard framings (establishing, wide, medium, close_up, over_shoulder, two_shot,
//! tracking) placed from where the characters stand, with dialogue and cuts.

use super::timeline::*;
use serde::Deserialize;

/// The picture a shot list frames for: 2.39 to 1 on a 36 mm wide sensor.
const PICTURE: f32 = 2.39;
const SENSOR: f32 = 36.0;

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
/// `line_len` the spoken length of a dialogue line, `sight` how far one can see from the first point towards the
/// second (infinite if nothing is in the way).
///
/// The framing follows a camera operator's habits: distance from the lens and how much of the subject is in the
/// picture, eyes on the upper third, room in front of the face, faces three quarters on, and one side of the line
/// between two people kept through every shot of them, so that they keep looking at each other across cuts.
pub fn build(name: &str, shots: &[Shot], locate: &dyn Fn(&EntityRef) -> Option<Place>, ground: &dyn Fn(f32, f32) -> f32, line_len: &dyn Fn(&DialogueLine) -> f32, sight: &dyn Fn([f32; 3], [f32; 3]) -> f32) -> Result<Sequence, String> {
    if shots.is_empty() {
        return Err("shots is empty".into());
    }
    let mut seq = Sequence::new(name, 1.0, 24.0);
    seq.letterbox = 2.39;
    let mut t = 0.0f32;
    let mut sides: Vec<(EntityRef, EntityRef, [f32; 3])> = vec![];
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
        // the side of the line between two people that the camera keeps to, for every shot of them
        let side = match &other {
            Some((oref, _)) => {
                let known = sides.iter().find(|(a, b, _)| (a == &subj_ref && b == oref) || (a == oref && b == &subj_ref)).map(|x| x.2);
                known.unwrap_or_else(|| {
                    sides.push((subj_ref.clone(), oref.clone(), right));
                    right
                })
            }
            None => right,
        };
        // the picture is `h` metres high where the subject stands: how far back that is for a lens
        let back = |h: f32, focal: f32| h * focal * PICTURE / SENSOR;
        let eyes = [sp[0], sp[1] + sh_h * 0.435, sp[2]];
        // round to the side: a face three quarters on, and clear of whoever stands opposite
        let round = |deg: f32| {
            let turn = match &other {
                Some((_, (op, _, _))) => {
                    let d = ((op[0] - sp[0]).powi(2) + (op[2] - sp[2]).powi(2)).sqrt().max(0.5);
                    deg.to_radians().max((0.6 / d).min(1.0).asin()).min(1.2)
                }
                None => deg.to_radians(),
            };
            flat(ofs(ofs([0.0; 3], front, turn.cos()), side, turn.sin()))
        };
        // aim so that the eyes are on the upper third, with room in front of the face
        let aim = |pos: [f32; 3], h: f32, lead: f32| {
            let v = flat([eyes[0] - pos[0], 0.0, eyes[2] - pos[2]]);
            let r = [-v[2], 0.0, v[0]];
            let ahead = front[0] * r[0] + front[2] * r[2];
            ofs(ofs(eyes, up, -h / 6.0), r, ahead.clamp(-0.6, 0.6) / 0.6 * lead * h * PICTURE)
        };
        let lens = |f: f32| sh.focal_mm.unwrap_or(f).max(8.0);
        let (pos, look, focal, ap, push, held) = match sh.framing.as_str() {
            "establishing" => {
                let mid = match &other {
                    Some((_, (op, _, oh))) => {
                        let oh2 = head(*op, *oh);
                        [(s_head[0] + oh2[0]) * 0.5, (s_head[1] + oh2[1]) * 0.5, (s_head[2] + oh2[2]) * 0.5]
                    }
                    None => s_head,
                };
                let (a, b) = if other.is_some() { (side, front) } else { (front, side) };
                (ofs(ofs(ofs(mid, a, 22.0), b, 10.0), up, 9.0), ofs(mid, up, 1.5), lens(24.0), 8.0, 0.12, 0.0)
            }
            "wide" => {
                let (h, f) = (sh_h * 2.0, lens(28.0));
                let pos = ofs(ofs(s_head, round(25.0), back(h, f)), up, -0.1 * sh_h);
                (pos, aim(pos, h, 0.08), f, 5.6, 0.04, 0.08)
            }
            "medium" => {
                // from the waist up
                let (h, f) = (sh_h * 0.62, lens(40.0));
                let pos = ofs(eyes, round(30.0), back(h, f));
                (pos, aim(pos, h, 0.12), f, 4.0, 0.05, 0.18)
            }
            "close_up" => {
                // the head and the tops of the shoulders
                let (h, f) = (sh_h * 0.29, lens(85.0));
                let pos = ofs(ofs(eyes, round(32.0), back(h, f)), up, -0.01 * sh_h);
                (pos, aim(pos, h, 0.10), f, 2.0, 0.05, 0.2)
            }
            "over_shoulder" => {
                let (_, (op, _, oh)) = other.as_ref().unwrap();
                let o_head = head(*op, *oh);
                let f_o = flat([sp[0] - op[0], 0.0, sp[2] - op[2]]);
                let pos = ofs(ofs(ofs(o_head, f_o, -1.05), side, 0.42), up, 0.08);
                let f = lens(50.0);
                let d = ((sp[0] - pos[0]).powi(2) + (sp[2] - pos[2]).powi(2)).sqrt();
                let h = d * SENSOR / (f * PICTURE);
                // the listener's shoulder fills one side, the speaker sits on the other
                (pos, ofs(ofs(eyes, up, -h / 6.0), side, -0.09 * h * PICTURE), f, 2.8, 0.03, 0.2)
            }
            "two_shot" => {
                let (op, oh) = other.as_ref().map(|(_, p)| (p.0, p.2)).unwrap_or((ofs(sp, side, 1.5), sh_h));
                let o_head = head(op, oh);
                let mid = [(s_head[0] + o_head[0]) * 0.5, (s_head[1] + o_head[1]) * 0.5, (s_head[2] + o_head[2]) * 0.5];
                let sep = ((op[0] - sp[0]).powi(2) + (op[2] - sp[2]).powi(2)).sqrt();
                let axis = flat([op[0] - sp[0], 0.0, op[2] - sp[2]]);
                let perp = [-axis[2], 0.0, axis[0]];
                let perp = if perp[0] * side[0] + perp[2] * side[2] < 0.0 { [-perp[0], 0.0, -perp[2]] } else { perp };
                // wide enough for both with air at the edges, and never tighter than from the knees up
                let f = lens(32.0);
                let h = ((sep * 1.35 + 1.1) / PICTURE).max(sh_h.max(oh) * 0.8);
                (ofs(mid, perp, back(h, f)), ofs(mid, up, -h / 7.0), f, 4.0, 0.03, 0.08)
            }
            _ => {
                // tracking: follow the subject from behind and to the side, aiming at its head
                cam.follow = Some(Tracking { entity: subj_ref.clone(), offset: [0.0; 3] });
                cam.look_at_entity = Some(Tracking { entity: subj_ref.clone(), offset: [0.0, sh_h * 0.42, 0.0] });
                let off = ofs(ofs(ofs([0.0; 3], front, -4.0), right, 1.5), up, 1.8);
                k0.position = off;
                k1.position = off;
                (off, [0.0; 3], lens(35.0), 4.0, 0.0, 0.4)
            }
        };
        let mut focal = focal;
        cam.handheld = held;
        if cam.follow.is_none() {
            let g = ground(pos[0], pos[2]);
            let mut pos = [pos[0], pos[1].max(g + 0.4), pos[2]];
            // a wall in the way: come in front of it, on a wider lens so the framing stays
            let v = [pos[0] - eyes[0], pos[1] - eyes[1], pos[2] - eyes[2]];
            let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let open = sight(eyes, pos) - 0.25;
            if sh.framing != "establishing" && open < d {
                let near = open.max(0.6).min(d);
                pos = ofs(eyes, v, near / d);
                if sh.focal_mm.is_none() {
                    focal = (focal * near / d).max(18.0);
                }
            }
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
