//! Evaluation: a sequence and a time in, the state of every track out. Pure: no engine, no GPU, no clock,
//! so the same (sequence, t) always gives the same frame, and tests can check it.

use super::timeline::*;
use serde::Serialize;
use std::collections::BTreeMap;

/// Circle of confusion used for depth of field, mm (full frame convention).
pub const COC_MM: f32 = 0.03;

/// Horizontal field of view in degrees of a lens on a sensor of the given width.
pub fn hfov_deg(focal_mm: f32, sensor_mm: f32) -> f32 {
    2.0 * (sensor_mm / (2.0 * focal_mm.max(0.1))).atan().to_degrees()
}

/// Vertical field of view (what the renderer takes) for a horizontal one and a picture aspect (w / h).
pub fn vfov_deg(hfov: f32, aspect: f32) -> f32 {
    2.0 * ((hfov.to_radians() * 0.5).tan() / aspect.max(0.1)).atan().to_degrees()
}

/// Near and far limits of acceptable focus (metres; far is infinite past the hyperfocal distance).
pub fn dof_limits(focal_mm: f32, aperture: f32, focus_m: f32) -> (f32, f32) {
    let f = focal_mm / 1000.0;
    let c = COC_MM / 1000.0;
    let h = f * f / (aperture.max(0.1) * c) + f;
    let s = focus_m.max(f * 1.01);
    let near = s * (h - f) / (h + s - 2.0 * f);
    let far = if s < h { s * (h - f) / (h - s) } else { f32::INFINITY };
    (near, far)
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct EvalCamera {
    pub name: String,
    pub position: [f32; 3],
    /// Unit direction the camera looks.
    pub direction: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub focal_mm: f32,
    pub sensor_mm: f32,
    pub hfov_deg: f32,
    /// At 16:9; the renderer works it out for the real window.
    pub vfov_deg: f32,
    pub aperture: f32,
    pub focus_distance: f32,
    pub dof_near: f32,
    /// Metres, or -1 for infinity.
    pub dof_far: f32,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct EvalTransition {
    pub kind: Transition,
    /// 0..1 through the transition.
    pub progress: f32,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Default)]
pub struct EvalActor {
    pub entity: EntityRef,
    pub speaker: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation: Option<AnimKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<LookKey>,
    pub expressions: BTreeMap<String, f32>,
    /// 15 weights in the order of `phonemes::VISEMES`.
    pub visemes: [f32; 15],
    /// The strongest viseme now.
    pub viseme: &'static str,
    /// The dialogue line driving the visemes, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaking: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Subtitle {
    pub line: String,
    pub speaker: String,
    /// Wrapped lines (at most 2).
    pub lines: Vec<String>,
    pub start: f32,
    pub end: f32,
}

impl Subtitle {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct EvalLight {
    pub entity: EntityRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<f32>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Default)]
pub struct EvalMusic {
    pub cue: String,
    pub playing: bool,
    pub intensity: f32,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Frame {
    pub t: f32,
    pub frame: u32,
    pub active_camera: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<EvalCamera>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transition: Option<EvalTransition>,
    /// 0 = clear, 1 = black (fade_to_black, the dip of a dissolve).
    pub fade: f32,
    pub actors: Vec<EvalActor>,
    pub subtitles: Vec<Subtitle>,
    pub lights: Vec<EvalLight>,
    pub environment: BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<String>,
    pub music: EvalMusic,
    /// The last marker passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
}

// ------------------------------------------------------------------ interpolation

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Index of the segment [i, i+1] holding t, and the fraction through it. Before the first key: (0, 0);
/// after the last: (last, 0).
fn segment(ts: &[f32], t: f32) -> (usize, f32) {
    let n = ts.len();
    if n <= 1 || t <= ts[0] {
        return (0, 0.0);
    }
    if t >= ts[n - 1] {
        return (n - 1, 0.0);
    }
    let i = ts.partition_point(|k| *k <= t) - 1;
    let span = ts[i + 1] - ts[i];
    (i, if span > 1e-6 { (t - ts[i]) / span } else { 0.0 })
}

/// Interpolate N-vectors at keys `ts` with an easing per segment. Catmull-Rom is a cardinal Hermite spline
/// through every key with tangents scaled for uneven key spacing, so it is smooth (C1) in time.
pub fn interp<const N: usize>(ts: &[f32], vs: &[[f32; N]], eases: &[Easing], t: f32) -> [f32; N] {
    let n = ts.len();
    if n == 0 {
        return [0.0; N];
    }
    let (i, u) = segment(ts, t);
    if u == 0.0 {
        return vs[i];
    }
    let (a, b) = (vs[i], vs[i + 1]);
    let mut out = [0.0; N];
    match eases[i] {
        Easing::Step => return a,
        Easing::Linear => {
            for k in 0..N {
                out[k] = a[k] + (b[k] - a[k]) * u;
            }
        }
        Easing::EaseInOut => {
            let s = smooth(u);
            for k in 0..N {
                out[k] = a[k] + (b[k] - a[k]) * s;
            }
        }
        Easing::CatmullRom => {
            let dt = ts[i + 1] - ts[i];
            let tangent = |j: usize, k: usize| -> f32 {
                // slope at key j (units per second), from its neighbours
                let (l, r) = (j.saturating_sub(1), (j + 1).min(n - 1));
                let span = ts[r] - ts[l];
                if span <= 1e-6 { 0.0 } else { (vs[r][k] - vs[l][k]) / span }
            };
            let (u2, u3) = (u * u, u * u * u);
            let (h00, h10, h01, h11) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, -2.0 * u3 + 3.0 * u2, u3 - u2);
            for k in 0..N {
                out[k] = h00 * a[k] + h10 * dt * tangent(i, k) + h01 * b[k] + h11 * dt * tangent(i + 1, k);
            }
        }
    }
    out
}

fn unwrap_angles(v: &mut [f32]) {
    for i in 1..v.len() {
        while v[i] - v[i - 1] > 180.0 {
            v[i] -= 360.0;
        }
        while v[i] - v[i - 1] < -180.0 {
            v[i] += 360.0;
        }
    }
}

pub fn dir_from_yaw_pitch(yaw: f32, pitch: f32) -> [f32; 3] {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    [y.sin() * p.cos(), p.sin(), -y.cos() * p.cos()]
}

pub fn yaw_pitch_of(d: [f32; 3]) -> (f32, f32) {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-9);
    let (x, y, z) = (d[0] / l, d[1] / l, d[2] / l);
    (x.atan2(-z).to_degrees(), y.clamp(-1.0, 1.0).asin().to_degrees())
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn len(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = len(a).max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn lerp3(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u]
}

/// Entity positions for tracking: given a reference, where it is (site frame), if known.
pub type Locate<'a> = &'a dyn Fn(&EntityRef) -> Option<[f32; 3]>;

/// Evaluate one camera track at t.
pub fn eval_camera(c: &CameraTrack, t: f32, locate: Locate, y0: f32) -> Option<EvalCamera> {
    if c.keys.is_empty() {
        return None;
    }
    let ts: Vec<f32> = c.keys.iter().map(|k| k.t).collect();
    let eases: Vec<Easing> = c.keys.iter().map(|k| k.ease.unwrap_or(c.ease)).collect();
    let lift = if c.follow.is_some() { 0.0 } else { y0 };
    let up = |p: [f32; 3]| [p[0], p[1] + lift, p[2]];
    let pos: Vec<[f32; 3]> = c.keys.iter().map(|k| up(k.position)).collect();
    let mut position = interp(&ts, &pos, &eases, t);
    let all_look = c.keys.iter().all(|k| k.look_at.is_some());
    let follow_base = c.follow.as_ref().and_then(|f| locate(&f.entity).map(|p| add(p, f.offset)));
    if let Some(b) = follow_base {
        position = add(position, b);
    }
    let mut direction = if all_look {
        let tg: Vec<[f32; 3]> = c.keys.iter().map(|k| up(k.look_at.unwrap_or_default())).collect();
        let mut target = interp(&ts, &tg, &eases, t);
        if let Some(b) = follow_base {
            target = add(target, b);
        }
        norm(sub(target, position))
    } else {
        let mut yaws: Vec<f32> = vec![];
        let mut pitches: Vec<f32> = vec![];
        for k in &c.keys {
            let (y, p) = match k.look_at {
                Some(l) => yaw_pitch_of(sub(l, k.position)),
                None => (k.yaw, k.pitch),
            };
            yaws.push(y);
            pitches.push(p);
        }
        unwrap_angles(&mut yaws);
        let yp: Vec<[f32; 2]> = yaws.iter().zip(&pitches).map(|(y, p)| [*y, *p]).collect();
        let [y, p] = interp(&ts, &yp, &eases, t);
        dir_from_yaw_pitch(y, p.clamp(-89.9, 89.9))
    };
    let mut aim_dist = None;
    if let Some(la) = &c.look_at_entity
        && let Some(p) = locate(&la.entity) {
            let target = add(p, la.offset);
            aim_dist = Some(len(sub(target, position)));
            direction = norm(sub(target, position));
        }
    let sc: Vec<[f32; 5]> = c.keys.iter().map(|k| [k.roll, k.focal_mm, k.sensor_mm, k.aperture, k.focus_distance]).collect();
    // lens settings ease rather than overshoot on the spline
    let lens_eases: Vec<Easing> = eases.iter().map(|e| if *e == Easing::CatmullRom { Easing::EaseInOut } else { *e }).collect();
    let [roll, focal, sensor, aperture, mut focus] = interp(&ts, &sc, &lens_eases, t);
    if focus <= 0.0 {
        let (i, _) = segment(&ts, t);
        let k = &c.keys[i];
        focus = aim_dist.or_else(|| k.look_at.map(|l| len(sub(l, k.position)))).unwrap_or(10.0);
    }
    let (yaw, pitch) = yaw_pitch_of(direction);
    let hf = hfov_deg(focal, sensor);
    let (near, far) = dof_limits(focal, aperture, focus);
    Some(EvalCamera {
        name: c.name.clone(),
        position,
        direction,
        yaw,
        pitch,
        roll,
        focal_mm: focal,
        sensor_mm: sensor,
        hfov_deg: hf,
        vfov_deg: vfov_deg(hf, 16.0 / 9.0),
        aperture,
        focus_distance: focus,
        dof_near: near,
        dof_far: if far.is_finite() { far } else { -1.0 },
    })
}

/// The camera the cut track chooses at t: (index of the cut in force, camera name). A cut at exactly t is in
/// force at t.
pub fn active_cut(s: &Sequence, t: f32) -> (Option<usize>, String) {
    if s.cuts.is_empty() {
        return (None, s.cameras.first().map(|c| c.name.clone()).unwrap_or_default());
    }
    let i = s.cuts.partition_point(|c| c.t <= t + 1e-5);
    if i == 0 {
        return (None, s.cuts[0].camera.clone());
    }
    (Some(i - 1), s.cuts[i - 1].camera.clone())
}

fn blend_camera(a: &EvalCamera, b: &EvalCamera, u: f32, whip: bool) -> EvalCamera {
    let s = smooth(u);
    // a whip pan swings the direction fast in the middle; the position eases
    let du = if whip { smooth(smooth(u)) } else { s };
    let (ya, pa) = (a.yaw, a.pitch);
    let (mut yb, pb) = (b.yaw, b.pitch);
    while yb - ya > 180.0 {
        yb -= 360.0;
    }
    while yb - ya < -180.0 {
        yb += 360.0;
    }
    let direction = dir_from_yaw_pitch(ya + (yb - ya) * du, pa + (pb - pa) * du);
    let m = |x: f32, y: f32| x + (y - x) * s;
    let focal = m(a.focal_mm, b.focal_mm);
    let sensor = m(a.sensor_mm, b.sensor_mm);
    let hf = hfov_deg(focal, sensor);
    let (yaw, pitch) = yaw_pitch_of(direction);
    EvalCamera {
        name: if u < 0.5 { a.name.clone() } else { b.name.clone() },
        position: lerp3(a.position, b.position, s),
        direction,
        yaw,
        pitch,
        roll: m(a.roll, b.roll),
        focal_mm: focal,
        sensor_mm: sensor,
        hfov_deg: hf,
        vfov_deg: vfov_deg(hf, 16.0 / 9.0),
        aperture: m(a.aperture, b.aperture),
        focus_distance: m(a.focus_distance, b.focus_distance),
        dof_near: m(a.dof_near, b.dof_near),
        dof_far: if a.dof_far < 0.0 || b.dof_far < 0.0 { -1.0 } else { m(a.dof_far, b.dof_far) },
    }
}

/// Subtitle chunks of a line: at most two lines of `width` characters each, timed from its words.
pub fn subtitle_chunks(l: &DialogueLine, width: usize) -> Vec<Subtitle> {
    let words: Vec<WordTime> = if l.words.is_empty() {
        let ws: Vec<&str> = l.text.split_whitespace().collect();
        let n = ws.len().max(1) as f32;
        let d = l.duration.max(0.5);
        ws.iter().enumerate().map(|(i, w)| WordTime { word: w.to_string(), start: d * i as f32 / n, end: d * (i + 1) as f32 / n }).collect()
    } else {
        l.words.clone()
    };
    let mut out = vec![];
    let mut lines: Vec<String> = vec![String::new()];
    let mut first_start = None;
    let mut last_end = 0.0;
    let flush = |lines: &mut Vec<String>, out: &mut Vec<Subtitle>, s: f32, e: f32| {
        let ls: Vec<String> = lines.drain(..).filter(|x| !x.is_empty()).collect();
        if !ls.is_empty() {
            out.push(Subtitle { line: l.id.clone(), speaker: l.speaker.clone(), lines: ls, start: l.start + s, end: l.start + e });
        }
        lines.push(String::new());
    };
    for w in &words {
        let cur = lines.last().unwrap().len();
        if cur > 0 && cur + 1 + w.word.len() > width {
            if lines.len() >= 2 {
                flush(&mut lines, &mut out, first_start.unwrap_or(0.0), last_end);
                first_start = None;
            } else {
                lines.push(String::new());
            }
        }
        let cur = lines.last_mut().unwrap();
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&w.word);
        first_start.get_or_insert(w.start);
        last_end = w.end;
    }
    flush(&mut lines, &mut out, first_start.unwrap_or(0.0), last_end);
    // each chunk stays up until the next begins; the last a little after the line (at least 1 s on screen)
    let n = out.len();
    for i in 0..n {
        let next = if i + 1 < n { out[i + 1].start } else { (out[i].end + 0.35).max(out[i].start + 1.0) };
        out[i].end = next;
    }
    if let Some(f) = out.first_mut() {
        f.start = l.start;
    }
    out
}

fn eval_actor(a: &ActorTrack, t: f32) -> EvalActor {
    let mut out = EvalActor { entity: a.entity.clone(), speaker: a.speaker.clone(), viseme: "sil", ..Default::default() };
    if !a.transform.is_empty() {
        let ts: Vec<f32> = a.transform.iter().map(|k| k.t).collect();
        let eases: Vec<Easing> = a.transform.iter().map(|k| k.ease.unwrap_or(a.ease)).collect();
        let ps: Vec<[f32; 3]> = a.transform.iter().map(|k| k.position).collect();
        out.position = Some(interp(&ts, &ps, &eases, t));
        let mut yaws: Vec<f32> = a.transform.iter().map(|k| k.rotation[0]).collect();
        unwrap_angles(&mut yaws);
        let rs: Vec<[f32; 3]> = a.transform.iter().zip(&yaws).map(|(k, y)| [*y, k.rotation[1], k.rotation[2]]).collect();
        let le: Vec<Easing> = eases.iter().map(|e| if *e == Easing::CatmullRom { Easing::EaseInOut } else { *e }).collect();
        let mut r = interp(&ts, &rs, &le, t);
        r[0] = r[0].rem_euclid(360.0);
        out.rotation = Some(r);
    }
    out.animation = a.animations.iter().rev().find(|k| k.t <= t + 1e-5).cloned();
    if !a.look_at.is_empty() {
        let i = a.look_at.partition_point(|k| k.t <= t + 1e-5);
        if i > 0 {
            let mut k = a.look_at[i - 1].clone();
            // weights ease from one key to the next
            if let Some(n) = a.look_at.get(i) {
                let u = smooth((t - k.t) / (n.t - k.t).max(1e-6));
                if n.entity == k.entity && n.point == k.point {
                    k.weight += (n.weight - k.weight) * u;
                }
            }
            out.look_at = Some(k);
        }
    }
    if !a.expressions.is_empty() {
        let names: std::collections::BTreeSet<&String> = a.expressions.iter().flat_map(|k| k.weights.keys()).collect();
        let ts: Vec<f32> = a.expressions.iter().map(|k| k.t).collect();
        let eases = vec![Easing::EaseInOut; ts.len()];
        for n in names {
            let vs: Vec<[f32; 1]> = a.expressions.iter().map(|k| [k.weights.get(n).copied().unwrap_or(0.0)]).collect();
            let v = interp(&ts, &vs, &eases, t)[0];
            out.expressions.insert(n.clone(), (v * 1000.0).round() / 1000.0);
        }
    }
    out.visemes[0] = 1.0;
    for c in &a.visemes {
        if c.frames.is_empty() || c.fps <= 0.0 {
            continue;
        }
        let f = (t - c.start) * c.fps;
        if f < 0.0 || f > (c.frames.len() - 1) as f32 {
            continue;
        }
        let i = f.floor() as usize;
        let j = (i + 1).min(c.frames.len() - 1);
        let u = f - i as f32;
        for k in 0..15 {
            out.visemes[k] = c.frames[i][k] + (c.frames[j][k] - c.frames[i][k]) * u;
        }
        out.speaking = Some(c.line.clone());
        break;
    }
    let best = (0..15).max_by(|x, y| out.visemes[*x].total_cmp(&out.visemes[*y])).unwrap_or(0);
    out.viseme = super::phonemes::VISEMES[best];
    out
}

fn hex(c: &str) -> [f32; 3] {
    let v = crate::game_ui::color(c).unwrap_or(0xffff_ffff);
    [(v & 0xff) as f32, ((v >> 8) & 0xff) as f32, ((v >> 16) & 0xff) as f32]
}

fn to_hex(c: [f32; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0].round().clamp(0.0, 255.0) as u8, c[1].round().clamp(0.0, 255.0) as u8, c[2].round().clamp(0.0, 255.0) as u8)
}

fn eval_light(l: &LightTrack, t: f32) -> EvalLight {
    let mut out = EvalLight { entity: l.entity.clone(), color: None, brightness: None, range: None };
    let le = |e: Easing| if e == Easing::CatmullRom { Easing::EaseInOut } else { e };
    let with = |f: &dyn Fn(&LightKey) -> Option<[f32; 3]>| -> Option<[f32; 3]> {
        let ks: Vec<(f32, [f32; 3])> = l.keys.iter().filter_map(|k| f(k).map(|v| (k.t, v))).collect();
        if ks.is_empty() {
            return None;
        }
        let ts: Vec<f32> = ks.iter().map(|k| k.0).collect();
        let vs: Vec<[f32; 3]> = ks.iter().map(|k| k.1).collect();
        Some(interp(&ts, &vs, &vec![le(l.ease); ts.len()], t))
    };
    out.color = with(&|k| k.color.as_deref().map(hex)).map(to_hex);
    out.brightness = with(&|k| k.brightness.map(|b| [b, 0.0, 0.0])).map(|v| v[0]);
    out.range = with(&|k| k.range.map(|b| [b, 0.0, 0.0])).map(|v| v[0]);
    out
}

/// The whole state at t (no entity positions: tracking cameras keep their key offsets).
#[cfg_attr(not(test), allow(dead_code))]
pub fn eval(s: &Sequence, t: f32) -> Frame {
    eval_with(s, t, &|_| None)
}

/// The whole state at t, with entity positions for tracking cameras.
pub fn eval_with(s: &Sequence, t: f32, locate: Locate) -> Frame {
    eval_full(s, t, locate, 0.0)
}

/// The whole state at t; `y0` is the ground height at the sequence's `ground_anchor` (0 without one).
pub fn eval_full(s: &Sequence, t: f32, locate: Locate, y0: f32) -> Frame {
    let y0 = if s.ground_anchor.is_some() { y0 } else { 0.0 };
    let t = t.clamp(0.0, s.duration.max(0.0));
    let (ci, cam_name) = active_cut(s, t);
    let mut camera = s.camera(&cam_name).and_then(|c| eval_camera(c, t, locate, y0));
    let mut transition = None;
    let mut fade: f32 = 0.0;
    if let Some(i) = ci {
        let cut = &s.cuts[i];
        let prev_name = if i > 0 { s.cuts[i - 1].camera.clone() } else { s.cameras.first().map(|c| c.name.clone()).unwrap_or_default() };
        let d = cut.duration.max(0.0);
        let since = t - cut.t;
        match cut.transition {
            Transition::Dissolve | Transition::Whip if d > 0.0 && since < d => {
                let u = (since / d).clamp(0.0, 1.0);
                if let (Some(a), Some(b)) = (s.camera(&prev_name).and_then(|c| eval_camera(c, t, locate, y0)), camera.as_ref()) {
                    camera = Some(blend_camera(&a, b, u, cut.transition == Transition::Whip));
                }
                if cut.transition == Transition::Dissolve {
                    // one view is drawn, so a dissolve is a soft move between the cameras with a light dip
                    fade = fade.max(0.35 * (std::f32::consts::PI * u).sin());
                }
                transition = Some(EvalTransition { kind: cut.transition, progress: u, from: prev_name, to: cut.camera.clone() });
            }
            Transition::FadeToBlack if d > 0.0 && since < d * 0.5 => {
                let u = since / (d * 0.5);
                fade = fade.max(1.0 - u);
                transition = Some(EvalTransition { kind: cut.transition, progress: 0.5 + 0.5 * u, from: prev_name, to: cut.camera.clone() });
            }
            _ => {}
        }
    }
    // a fade to black starts before its cut
    let next = s.cuts.partition_point(|c| c.t <= t + 1e-5);
    if let Some(n) = s.cuts.get(next)
        && n.transition == Transition::FadeToBlack && n.duration > 0.0 && t >= n.t - n.duration * 0.5 {
            let u = (t - (n.t - n.duration * 0.5)) / (n.duration * 0.5);
            fade = fade.max(u.clamp(0.0, 1.0));
            transition = Some(EvalTransition { kind: n.transition, progress: 0.5 * u, from: cam_name.clone(), to: n.camera.clone() });
        }
    let actors = s.actors.iter().map(|a| eval_actor(a, t)).collect();
    let mut subtitles = vec![];
    if s.subtitles {
        for l in &s.dialogue {
            if t < l.start || t > l.end() + 1.5 {
                continue;
            }
            for c in subtitle_chunks(l, 42) {
                if t >= c.start && t < c.end {
                    subtitles.push(c);
                }
            }
        }
    }
    let lights = s.lights.iter().map(|l| eval_light(l, t)).collect();
    let mut environment = BTreeMap::new();
    let names: std::collections::BTreeSet<&String> = s.environment.iter().flat_map(|k| k.values.keys()).collect();
    for n in names {
        let ks: Vec<(f32, f32)> = s.environment.iter().filter_map(|k| k.values.get(n).map(|v| (k.t, *v))).collect();
        let ts: Vec<f32> = ks.iter().map(|k| k.0).collect();
        let vs: Vec<[f32; 1]> = ks.iter().map(|k| [k.1]).collect();
        environment.insert(n.clone(), interp(&ts, &vs, &vec![Easing::EaseInOut; ts.len()], t)[0]);
    }
    let weather = s.environment.iter().rev().find(|k| k.t <= t + 1e-5 && k.weather.is_some()).and_then(|k| k.weather.clone());
    let mut music = EvalMusic::default();
    for k in s.music.iter().filter(|k| k.t <= t + 1e-5) {
        match k.action.as_str() {
            "cue" => {
                music.cue = k.cue.clone();
                music.playing = true;
                music.intensity = k.intensity;
            }
            "stop" => music.playing = false,
            "intensity" => {
                let u = if k.fade > 0.0 { ((t - k.t) / k.fade).clamp(0.0, 1.0) } else { 1.0 };
                music.intensity += (k.intensity - music.intensity) * u;
            }
            _ => {}
        }
    }
    let marker = s.markers.iter().rev().find(|m| m.t <= t + 1e-5).map(|m| m.name.clone());
    Frame {
        t,
        frame: (t * s.fps).round() as u32,
        active_camera: cam_name,
        camera,
        transition,
        fade: fade.clamp(0.0, 1.0),
        actors,
        subtitles,
        lights,
        environment,
        weather,
        music,
        marker,
    }
}

/// Something that happens at one instant on a track.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub enum Fired {
    Cut(String),
    Anim { actor: usize, key: AnimKey },
    Line(String),
    Music(MusicKey),
    Sfx(SfxKey),
    Event(EventKey),
    Marker(String),
    Weather(String),
}

/// Instants in (t0, t1]; with `t0 < 0` also those at exactly 0.
pub fn fired_between(s: &Sequence, t0: f32, t1: f32) -> Vec<(f32, Fired)> {
    let hit = |t: f32| t > t0 && t <= t1 + 1e-5;
    let mut out = vec![];
    for c in &s.cuts {
        if hit(c.t) {
            out.push((c.t, Fired::Cut(c.camera.clone())));
        }
    }
    for (i, a) in s.actors.iter().enumerate() {
        for k in &a.animations {
            if hit(k.t) {
                out.push((k.t, Fired::Anim { actor: i, key: k.clone() }));
            }
        }
    }
    for l in &s.dialogue {
        if hit(l.start) {
            out.push((l.start, Fired::Line(l.id.clone())));
        }
    }
    for k in &s.music {
        if hit(k.t) {
            out.push((k.t, Fired::Music(k.clone())));
        }
    }
    for k in &s.sfx {
        if hit(k.t) {
            out.push((k.t, Fired::Sfx(k.clone())));
        }
    }
    for k in &s.events {
        if hit(k.t) {
            out.push((k.t, Fired::Event(k.clone())));
        }
    }
    for k in &s.markers {
        if hit(k.t) {
            out.push((k.t, Fired::Marker(k.name.clone())));
        }
    }
    for k in &s.environment {
        if let Some(w) = &k.weather
            && hit(k.t) {
                out.push((k.t, Fired::Weather(w.clone())));
            }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}
