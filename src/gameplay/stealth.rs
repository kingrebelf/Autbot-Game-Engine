//! Perception and detection: guards, police, enemies and witnesses notice the player by sight and
//! by sound.
//!
//! Every actor with an observer tag (default `guard`, `police`, `enemy`, `witness`) has:
//! - **Sight**: a vision cone (`fov` degrees, `range` metres) plus a short all-round `peripheral_range`.
//!   Ranges shrink in the dark (at light 0 they are `dark_factor` x normal) and change with the
//!   player's stance: crouched x`crouch`, running x`run`, in a vehicle x`vehicle`. Line of sight is
//!   checked with the world view.
//! - **Hearing**: noise engine events (`gunshot`, `explosion`, `noise`, with `{position, loudness}`
//!   where loudness is the radius in metres) and the player's footsteps (radius by stance: running,
//!   walking, crouched).
//! - **A detection meter** 0..1 that rises while the player is visible (faster when close and in
//!   the middle of the cone) and falls when not. Footsteps raise it only up to `hearing_cap`.
//!
//! States: `unaware` -> `suspicious` (meter >= `suspicious`; the observer looks) -> `searching` (goes
//! to the last sighting or noise, asked for with an `npc_behave` call) -> `alerted` (meter reaches
//! 1: the player is detected). An alerted observer that loses the player for `lose_seconds` goes
//! back to searching; searching ends after `calm_down` seconds without news.
//!
//! Disguises and allowed areas: `rules` list `{tag, allowed}`; while `allowed` (a condition, e.g.
//! wearing the right uniform) holds, observers with that tag ignore the player (they still hear
//! gunshots). Conditions need the game state, so [`stealth_tick`] evaluates them; [`Stealth::tick`]
//! on its own only honours rules whose condition is a constant.
//!
//! ```json
//! {"stealth": {"observer_tags": ["guard", "police"], "fov": 110, "range": 35, "peripheral_range": 8,
//!   "rise_rate": 1.2, "decay_rate": 0.2, "suspicious": 0.35, "calm_down": 10,
//!   "footsteps": {"run": 12, "walk": 5, "crouch": 1.5},
//!   "noise_kinds": {"gunshot": 60, "explosion": 120, "noise": 15},
//!   "rules": [{"tag": "guard", "allowed": {"item": "guard_uniform"}}]}}
//! ```
//!
//! Events: `observer_suspicious`, `observer_alerted`, `observer_lost_player`, `observer_calmed`,
//! `noise_heard`, `detected` (the first observer is alerted), `undetected` (none is any more).

use super::cond::Node;
use super::reputation::{merge_config, num_param, vec3_param};
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Observers with `tag` ignore the player while `allowed` holds.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub tag: String,
    #[serde(default)]
    pub allowed: Cond,
}

/// Footstep hearing radii in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Footsteps {
    pub run: f64,
    pub walk: f64,
    pub crouch: f64,
}

impl Default for Footsteps {
    fn default() -> Self {
        Footsteps { run: 12.0, walk: 5.0, crouch: 1.5 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StealthConfig {
    pub observer_tags: Vec<String>,
    /// Vision cone width in degrees.
    pub fov: f64,
    /// Vision cone length in metres.
    pub range: f64,
    /// All-round sight distance in metres.
    pub peripheral_range: f64,
    pub eye_height: f64,
    /// Range multiplier in total darkness (light 0); full range at light 1.
    pub dark_factor: f64,
    pub crouch: f64,
    pub run: f64,
    pub vehicle: f64,
    /// Meter gain per second at full visibility.
    pub rise_rate: f64,
    /// Meter loss per second while the player is not seen.
    pub decay_rate: f64,
    /// Meter level that makes an observer suspicious.
    pub suspicious: f64,
    /// Seconds an alerted observer keeps chasing an unseen player before searching.
    pub lose_seconds: f64,
    /// Seconds a search lasts without new sightings or noises.
    pub calm_down: f64,
    pub footsteps: Footsteps,
    /// Meter gain per second from hearing footsteps, and the most footsteps alone can reach.
    pub hearing_rate: f64,
    pub hearing_cap: f64,
    /// Player speed (m/s) above which footsteps are heard.
    pub moving_speed: f64,
    /// Engine event kinds that are noises, with their default loudness in metres.
    pub noise_kinds: BTreeMap<String, f64>,
    pub rules: Vec<Rule>,
}

impl Default for StealthConfig {
    fn default() -> Self {
        StealthConfig {
            observer_tags: ["guard", "police", "enemy", "witness"].iter().map(|s| s.to_string()).collect(),
            fov: 110.0,
            range: 35.0,
            peripheral_range: 8.0,
            eye_height: 1.6,
            dark_factor: 0.5,
            crouch: 0.6,
            run: 1.3,
            vehicle: 1.5,
            rise_rate: 1.2,
            decay_rate: 0.2,
            suspicious: 0.35,
            lose_seconds: 3.0,
            calm_down: 10.0,
            footsteps: Footsteps::default(),
            hearing_rate: 0.5,
            hearing_cap: 0.6,
            moving_speed: 0.5,
            noise_kinds: [("gunshot", 60.0), ("explosion", 120.0), ("noise", 15.0)].iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            rules: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Awareness {
    #[default]
    Unaware,
    Suspicious,
    Searching,
    Alerted,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Observer {
    pub state: Awareness,
    pub meter: f64,
    /// Where the observer is going to look.
    pub target: Option<[f64; 3]>,
    pub last_seen: Option<[f64; 3]>,
    /// Searching: seconds left. Alerted: seconds since the player was last seen.
    pub timer: f64,
    #[serde(skip)]
    stamp: u64,
}

/// A noise made through the `stealth_noise` operation, heard on the next tick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    pub position: [f64; 3],
    pub loudness: f64,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stealth {
    /// True while any observer is alerted.
    pub spotted: bool,
    pub config: StealthConfig,
    pub observers: BTreeMap<u32, Observer>,
    pub pending_noises: Vec<Noise>,
    #[serde(skip)]
    frame: u64,
}

fn behave(o: &mut Out, id: u32, p: [f64; 3]) {
    o.effect(Effect::Call { method: "npc_behave".into(), params: json!({"id": id, "goto": [p[0], p[2]]}) });
}

fn start_search(ob: &mut Observer, id: u32, at: [f64; 3], calm: f64, o: &mut Out) {
    ob.state = Awareness::Searching;
    ob.timer = calm;
    ob.target = Some(at);
    behave(o, id, at);
}

impl Stealth {
    /// Change settings; keys not given keep their value.
    pub fn configure(&mut self, v: &Value) -> Result<(), String> {
        let cfg: StealthConfig = merge_config(&self.config, v, "stealth")?;
        if !(cfg.fov > 0.0 && cfg.fov <= 360.0) {
            return Err(format!("stealth fov must be 1..360 degrees, got {}", cfg.fov));
        }
        if !(0.0 < cfg.suspicious && cfg.suspicious < 1.0) {
            return Err(format!("stealth suspicious must be between 0 and 1, got {}", cfg.suspicious));
        }
        let nonneg = [
            ("range", cfg.range),
            ("peripheral_range", cfg.peripheral_range),
            ("dark_factor", cfg.dark_factor),
            ("crouch", cfg.crouch),
            ("run", cfg.run),
            ("vehicle", cfg.vehicle),
            ("rise_rate", cfg.rise_rate),
            ("decay_rate", cfg.decay_rate),
            ("lose_seconds", cfg.lose_seconds),
            ("calm_down", cfg.calm_down),
            ("hearing_rate", cfg.hearing_rate),
            ("hearing_cap", cfg.hearing_cap),
            ("footsteps.run", cfg.footsteps.run),
            ("footsteps.walk", cfg.footsteps.walk),
            ("footsteps.crouch", cfg.footsteps.crouch),
        ];
        for (k, x) in nonneg {
            if !(x.is_finite() && x >= 0.0) {
                return Err(format!("stealth {k} must be 0 or more, got {x}"));
            }
        }
        for (k, x) in &cfg.noise_kinds {
            if !(x.is_finite() && *x >= 0.0) {
                return Err(format!("stealth noise kind '{k}': loudness must be 0 or more metres, got {x}"));
            }
        }
        for r in &cfg.rules {
            if r.tag.is_empty() {
                return Err("stealth rule needs a \"tag\" (the observer tag it applies to)".into());
            }
        }
        self.config = cfg;
        Ok(())
    }

    /// One frame, honouring only rules whose condition is a constant (see [`stealth_tick`]).
    pub fn tick(&mut self, dt: f64, v: &WorldView, o: &mut Out) {
        let allowed: Vec<String> = self.config.rules.iter().filter(|r| matches!(r.allowed.node, Node::Const(true))).map(|r| r.tag.clone()).collect();
        self.tick_with(dt, v, &allowed, o);
    }

    /// One frame; observers with any tag in `ignore_tags` do not notice the player (disguises).
    pub fn tick_with(&mut self, dt: f64, v: &WorldView, ignore_tags: &[String], o: &mut Out) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.frame = self.frame.wrapping_add(1);
        let frame = self.frame;
        let cfg = &self.config;
        let stance = if v.player_in_vehicle {
            cfg.vehicle
        } else if v.player_crouched {
            cfg.crouch
        } else if v.player_running {
            cfg.run
        } else {
            1.0
        };
        let light = cfg.dark_factor + (1.0 - cfg.dark_factor) * v.light.clamp(0.0, 1.0);
        let range = cfg.range * stance * light;
        let prange = cfg.peripheral_range * stance * light;
        let half_fov = cfg.fov / 2.0;
        let steps = if v.player_in_vehicle || v.player_speed <= cfg.moving_speed {
            0.0
        } else if v.player_crouched {
            cfg.footsteps.crouch
        } else if v.player_running {
            cfg.footsteps.run
        } else {
            cfg.footsteps.walk
        };
        let player = v.player_pos;
        let target = [player[0], player[1] + if v.player_crouched { 0.6 } else { 1.0 }, player[2]];
        // noises this frame
        let mut noises: Vec<Noise> = std::mem::take(&mut self.pending_noises);
        for e in v.engine_events {
            if let Some(default) = cfg.noise_kinds.get(&e.kind) {
                let pos = e.data.get("position").or_else(|| e.data.get("pos")).and_then(|p| p.as_array()).and_then(|a| {
                    let n: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
                    (n.len() == 3).then(|| [n[0], n[1], n[2]])
                });
                if let Some(position) = pos {
                    let loudness = e.data.get("loudness").and_then(|x| x.as_f64()).unwrap_or(*default);
                    noises.push(Noise { position, loudness, kind: e.kind.clone() });
                }
            }
        }
        let mut alerted_now = vec![];
        for a in v.actors {
            if !a.tags.iter().any(|t| cfg.observer_tags.contains(t)) {
                continue;
            }
            let ignore = a.tags.iter().any(|t| ignore_tags.contains(t));
            let ob = self.observers.entry(a.id).or_default();
            ob.stamp = frame;
            let d = dist(a.pos, player);
            // sight
            let mut vis = 0.0;
            if !ignore && d <= range.max(prange) {
                let dx = player[0] - a.pos[0];
                let dz = player[2] - a.pos[2];
                let flat = (dx * dx + dz * dz).sqrt();
                let angle = if flat < 1e-6 {
                    0.0
                } else {
                    let f = a.facing();
                    ((f[0] * dx + f[1] * dz) / flat).clamp(-1.0, 1.0).acos().to_degrees()
                };
                if d <= range && angle <= half_fov && range > 0.0 {
                    let closeness = 1.0 - d / range;
                    let centre = if half_fov > 0.0 { 1.0 - angle / half_fov } else { 1.0 };
                    vis = (0.25 + 0.75 * closeness) * (0.6 + 0.4 * centre);
                } else if d <= prange && prange > 0.0 {
                    vis = 0.2 + 0.3 * (1.0 - d / prange);
                }
                if vis > 0.0 && !v.can_see([a.pos[0], a.pos[1] + cfg.eye_height, a.pos[2]], target) {
                    vis = 0.0;
                }
            }
            let heard_steps = !ignore && steps > 0.0 && d <= steps;
            // the loudest noise this observer hears
            let heard = noises.iter().filter(|n| dist(a.pos, n.position) <= n.loudness).max_by(|x, y| x.loudness.total_cmp(&y.loudness));
            // meter
            if vis > 0.0 {
                ob.meter = (ob.meter + cfg.rise_rate * vis * dt).min(1.0);
                ob.last_seen = Some(player);
                ob.target = Some(player);
            } else if heard_steps && ob.meter < cfg.hearing_cap {
                ob.meter = (ob.meter + cfg.hearing_rate * dt).min(cfg.hearing_cap);
                ob.target = Some(player);
            } else if ob.state != Awareness::Alerted && !heard_steps {
                ob.meter = (ob.meter - cfg.decay_rate * dt).max(0.0);
            }
            if ob.meter >= 1.0 && ob.state != Awareness::Alerted {
                ob.state = Awareness::Alerted;
                ob.timer = 0.0;
                o.event("observer_alerted", json!({"id": a.id, "name": a.name, "position": player}));
                alerted_now.push(a.id);
                continue;
            }
            if let Some(n) = heard {
                if ob.state != Awareness::Alerted {
                    ob.meter = ob.meter.max(cfg.suspicious);
                    o.event("noise_heard", json!({"id": a.id, "position": n.position, "kind": n.kind, "loudness": n.loudness}));
                    start_search(ob, a.id, n.position, cfg.calm_down, o);
                    continue;
                }
            }
            match ob.state {
                Awareness::Alerted => {
                    if vis > 0.0 {
                        ob.timer = 0.0;
                    } else {
                        ob.timer += dt;
                        if ob.timer >= cfg.lose_seconds {
                            let at = ob.last_seen.unwrap_or(player);
                            o.event("observer_lost_player", json!({"id": a.id, "last_seen": at}));
                            ob.meter = ob.meter.min(0.9);
                            start_search(ob, a.id, at, cfg.calm_down, o);
                        }
                    }
                }
                Awareness::Unaware => {
                    if ob.meter >= cfg.suspicious {
                        ob.state = Awareness::Suspicious;
                        let at = ob.target.unwrap_or(player);
                        o.event("observer_suspicious", json!({"id": a.id, "position": at, "cause": if vis > 0.0 { "sight" } else { "sound" }}));
                    }
                }
                Awareness::Suspicious => {
                    if vis <= 0.0 {
                        let at = ob.target.unwrap_or(player);
                        start_search(ob, a.id, at, cfg.calm_down, o);
                    }
                }
                Awareness::Searching => {
                    if vis > 0.0 || heard_steps {
                        ob.timer = cfg.calm_down;
                    } else {
                        ob.timer -= dt;
                        if ob.timer <= 0.0 {
                            ob.state = Awareness::Unaware;
                            ob.meter = 0.0;
                            ob.target = None;
                            o.event("observer_calmed", json!({"id": a.id}));
                        }
                    }
                }
            }
        }
        // observers that left the world are forgotten
        self.observers.retain(|_, ob| ob.stamp == frame);
        let detected = self.observers.values().any(|ob| ob.state == Awareness::Alerted);
        if detected && !self.spotted {
            o.event("detected", json!({"by": alerted_now, "position": player}));
        } else if !detected && self.spotted {
            o.event("undetected", json!({}));
        }
        self.spotted = detected;
    }

    /// Is any observer alerted?
    pub fn detected(&self) -> bool {
        self.spotted
    }

    /// Everyone back to unaware.
    pub fn reset(&mut self) {
        self.observers.clear();
        self.spotted = false;
        self.pending_noises.clear();
    }

    pub fn summary(&self) -> Value {
        let count = |s: Awareness| self.observers.values().filter(|o| o.state == s).count();
        let watching: Vec<Value> = self
            .observers
            .iter()
            .filter(|(_, o)| o.state != Awareness::Unaware || o.meter > 0.0)
            .take(32)
            .map(|(id, o)| json!({"id": id, "state": o.state, "meter": o.meter}))
            .collect();
        json!({
            "detected": self.spotted,
            "observers": self.observers.len(),
            "alerted": count(Awareness::Alerted),
            "searching": count(Awareness::Searching),
            "suspicious": count(Awareness::Suspicious),
            "max_meter": self.observers.values().map(|o| o.meter).fold(0.0, f64::max),
            "watching": watching,
        })
    }
}

/// One frame of stealth with disguise rules evaluated against the whole game state. Prefer this to
/// calling [`Stealth::tick`] directly.
pub fn stealth_tick(g: &mut Gameplay, dt: f64, view: &WorldView, out: &mut Out) {
    let allowed: Vec<String> = g.stealth.config.rules.iter().filter(|r| r.allowed.eval(g, view)).map(|r| r.tag.clone()).collect();
    g.stealth.tick_with(dt, view, &allowed, out);
}

/// `const` parameter lists for op specs (`p` is a const fn, so this keeps them `'static`).
macro_rules! params {
    ($($e:expr),* $(,)?) => {{
        const P: &[OpParam] = &[$($e),*];
        P
    }};
}

pub fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec {
            name: "stealth_state",
            doc: "Whether the player is detected, and how many observers are alerted, searching or suspicious, with their detection meters.",
            params: &[],
            returns: "{detected, observers, alerted, searching, suspicious, max_meter, watching: [{id, state, meter}]}",
        },
        OpSpec { name: "stealth_observer", doc: "The perception state of one observer actor by id.", params: params![p("id", "int", true, "Actor id")], returns: "{id, state, meter, target, last_seen} or {id, state: \"unaware\"}" },
        OpSpec {
            name: "stealth_noise",
            doc: "Make a noise (a thrown bottle, a distraction) that observers within its loudness radius hear on the next frame and go to investigate.",
            params: params![p("position", "vec3", false, "Where (default: the player)"), p("loudness", "num", true, "Hearing radius in metres")],
            returns: "{queued: true}",
        },
        OpSpec { name: "stealth_configure", doc: "Change perception settings (fov, ranges, rates, footsteps, noise kinds, disguise rules). Keys not given are kept.", params: params![p("settings", "obj", true, "Settings as in the game's stealth key")], returns: "{ok: true}" },
        OpSpec { name: "stealth_reset", doc: "Make every observer unaware again and clear detection.", params: &[], returns: "{ok: true}" },
    ]
}

pub fn call(g: &mut Gameplay, op: &str, params: &Value, view: &WorldView, _out: &mut Out) -> Result<Value, String> {
    let s = &mut g.stealth;
    match op {
        "stealth_state" => Ok(s.summary()),
        "stealth_observer" => {
            let id = num_param(params, "id")?;
            if id < 0.0 || id > u32::MAX as f64 || id.fract() != 0.0 {
                return Err(format!("id must be a whole number 0..{}, got {id}", u32::MAX));
            }
            let id = id as u32;
            Ok(match s.observers.get(&id) {
                Some(o) => json!({"id": id, "state": o.state, "meter": o.meter, "target": o.target, "last_seen": o.last_seen}),
                None => json!({"id": id, "state": "unaware"}),
            })
        }
        "stealth_noise" => {
            let position = vec3_param(params, "position")?.unwrap_or(view.player_pos);
            let loudness = num_param(params, "loudness")?;
            if !(0.0..=1000.0).contains(&loudness) {
                return Err(format!("loudness must be 0..1000 metres, got {loudness}"));
            }
            if s.pending_noises.len() < 32 {
                s.pending_noises.push(Noise { position, loudness, kind: "noise".into() });
            }
            Ok(json!({"queued": true}))
        }
        "stealth_configure" => {
            s.configure(params.get("settings").ok_or("missing parameter 'settings'")?)?;
            Ok(json!({"ok": true}))
        }
        "stealth_reset" => {
            s.reset();
            Ok(json!({"ok": true}))
        }
        _ => Err(format!("no stealth operation '{op}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guard at the origin facing north (-Z).
    fn guard(id: u32) -> ActorView {
        ActorView { id, pos: [0.0; 3], yaw: 0.0, tags: vec!["guard".into()], name: "Guard".into() }
    }

    fn view<'a>(actors: &'a [ActorView], player: [f64; 3]) -> WorldView<'a> {
        let mut v = WorldView::empty();
        v.actors = actors;
        v.player_pos = player;
        v
    }

    fn run(s: &mut Stealth, v: &WorldView, seconds: f64) -> Out {
        let mut out = Out::default();
        let mut t = 0.0;
        while t < seconds {
            s.tick(0.1, v, &mut out);
            t += 0.1;
        }
        out
    }

    fn has(out: &Out, kind: &str) -> bool {
        out.events.iter().any(|e| e.kind == kind)
    }

    #[test]
    fn configure_and_errors() {
        let mut s = Stealth::default();
        s.configure(&json!({"fov": 90, "rules": [{"tag": "guard", "allowed": {"item": "uniform"}}]})).unwrap();
        assert_eq!(s.config.fov, 90.0);
        assert_eq!(s.config.range, 35.0, "other keys are kept");
        assert!(s.configure(&json!({"fov": 0})).unwrap_err().contains("fov"));
        assert!(s.configure(&json!({"fvo": 3})).unwrap_err().contains("fvo"));
        assert!(s.configure(&json!({"rules": [{"tag": "guard", "allowed": {"bogus": 1}}]})).unwrap_err().contains("bogus"));
        assert!(s.configure(&json!({"suspicious": 1.5})).is_err());
    }

    #[test]
    fn seen_in_cone_gets_detected() {
        let mut s = Stealth::default();
        let g = [guard(1)];
        let v = view(&g, [0.0, 0.0, -5.0]); // right in front
        let out = run(&mut s, &v, 1.5);
        assert!(has(&out, "observer_suspicious"));
        assert!(has(&out, "observer_alerted"));
        assert!(has(&out, "detected"));
        assert!(s.detected());
        // behind the guard, outside peripheral range: not seen
        let mut s = Stealth::default();
        let v = view(&g, [0.0, 0.0, 20.0]);
        run(&mut s, &v, 5.0);
        assert!(!s.detected());
        assert_eq!(s.observers[&1].meter, 0.0);
    }

    #[test]
    fn darkness_crouching_and_walls() {
        let g = [guard(1)];
        // 25 m away: seen in daylight, not in the dark (range 17.5) and not crouched in the dark
        let mut s = Stealth::default();
        let mut v = view(&g, [0.0, 0.0, -25.0]);
        run(&mut s, &v, 4.0);
        assert!(s.detected());
        let mut s = Stealth::default();
        v.light = 0.0;
        run(&mut s, &v, 4.0);
        assert!(!s.detected());
        // a wall blocks sight
        let mut s = Stealth::default();
        let wall = |_: [f64; 3], _: [f64; 3]| false;
        let mut v = view(&g, [0.0, 0.0, -5.0]);
        v.line_of_sight = Some(&wall);
        run(&mut s, &v, 4.0);
        assert!(!s.detected());
    }

    #[test]
    fn footsteps_and_noise_start_search() {
        let g = [guard(1)];
        // running behind the guard: heard, suspicious then searching, never alerted by sound alone
        let mut s = Stealth::default();
        let mut v = view(&g, [0.0, 0.0, 11.0]);
        v.player_running = true;
        v.player_speed = 5.0;
        let out = run(&mut s, &v, 3.0);
        assert!(has(&out, "observer_suspicious"));
        assert_eq!(s.observers[&1].state, Awareness::Searching);
        assert!(!s.detected());
        assert!(out.effects.iter().any(|e| matches!(e, Effect::Call { method, .. } if method == "npc_behave")));
        // crouching at the same spot: silent
        let mut s = Stealth::default();
        v.player_running = false;
        v.player_crouched = true;
        run(&mut s, &v, 3.0);
        assert_eq!(s.observers[&1].state, Awareness::Unaware);
        // a gunshot 40 m away is heard
        let mut s = Stealth::default();
        let shot = [GameEvent::new("gunshot", json!({"position": [40.0, 0.0, 0.0]}))];
        let mut v = view(&g, [100.0, 0.0, 100.0]);
        v.engine_events = &shot;
        let mut out = Out::default();
        s.tick(0.1, &v, &mut out);
        let n = out.events.iter().find(|e| e.kind == "noise_heard").unwrap();
        assert_eq!(n.data["kind"], "gunshot");
        assert_eq!(s.observers[&1].target, Some([40.0, 0.0, 0.0]));
    }

    #[test]
    fn lose_player_then_calm_down() {
        let g = [guard(1)];
        let mut s = Stealth::default();
        run(&mut s, &view(&g, [0.0, 0.0, -4.0]), 2.0);
        assert!(s.detected());
        let hidden = view(&g, [0.0, 0.0, 200.0]);
        let out = run(&mut s, &hidden, 3.5);
        assert!(has(&out, "observer_lost_player") && has(&out, "undetected"));
        assert_eq!(s.observers[&1].state, Awareness::Searching);
        assert_eq!(s.observers[&1].target, Some([0.0, 0.0, -4.0]));
        let out = run(&mut s, &hidden, 11.0);
        assert!(has(&out, "observer_calmed"));
        assert_eq!(s.observers[&1].state, Awareness::Unaware);
    }

    #[test]
    fn disguise_rules() {
        let g = [guard(1)];
        let v = view(&g, [0.0, 0.0, -4.0]);
        let mut gp = Gameplay::default();
        gp.stealth.configure(&json!({"rules": [{"tag": "guard", "allowed": {"flag": "uniform"}}]})).unwrap();
        gp.vars.insert("uniform".into(), json!(true));
        let mut out = Out::default();
        for _ in 0..30 {
            stealth_tick(&mut gp, 0.1, &v, &mut out);
        }
        assert!(!gp.stealth.detected(), "uniform lets the player pass");
        gp.vars.insert("uniform".into(), json!(false));
        for _ in 0..30 {
            stealth_tick(&mut gp, 0.1, &v, &mut out);
        }
        assert!(gp.stealth.detected());
        // Stealth::tick alone honours constant rules only
        let mut s = Stealth::default();
        s.configure(&json!({"rules": [{"tag": "guard"}]})).unwrap();
        run(&mut s, &v, 3.0);
        assert!(!s.detected());
    }

    #[test]
    fn save_round_trip_and_forgetting() {
        let g = [guard(1), guard(2)];
        let mut s = Stealth::default();
        s.configure(&json!({"rules": [{"tag": "police", "allowed": {"item": "badge"}}]})).unwrap();
        run(&mut s, &view(&g, [0.0, 0.0, -4.0]), 2.0);
        let v = serde_json::to_value(&s).unwrap();
        let back: Stealth = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        assert!(back.detected());
        assert_eq!(back.observers.len(), 2);
        let mut s = back;
        run(&mut s, &view(&g[..1], [0.0, 0.0, -4.0]), 0.1);
        assert_eq!(s.observers.len(), 1, "observers no longer in the world are forgotten");
    }

    #[test]
    fn ops_dispatch() {
        let mut gp = Gameplay::default();
        let g = [guard(1)];
        let v = view(&g, [50.0, 0.0, 50.0]);
        let mut out = Out::default();
        call(&mut gp, "stealth_noise", &json!({"position": [3.0, 0.0, 0.0], "loudness": 10}), &v, &mut out).unwrap();
        gp.stealth.tick(0.1, &v, &mut out);
        assert!(has(&out, "noise_heard"));
        let r = call(&mut gp, "stealth_observer", &json!({"id": 1}), &v, &mut out).unwrap();
        assert_eq!(r["state"], "searching");
        assert_eq!(call(&mut gp, "stealth_state", &json!({}), &v, &mut out).unwrap()["searching"], 1);
        assert!(call(&mut gp, "stealth_noise", &json!({"loudness": -1}), &v, &mut out).is_err());
        call(&mut gp, "stealth_reset", &json!({}), &v, &mut out).unwrap();
        assert!(gp.stealth.observers.is_empty());
        assert!(call(&mut gp, "stealth_configure", &json!({"settings": {"range": 50}}), &v, &mut out).is_ok());
        assert!(call(&mut gp, "stealth_nope", &json!({}), &v, &mut out).is_err());
    }
}
