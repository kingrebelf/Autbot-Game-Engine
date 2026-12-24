//! Where sounds are heard from: distance attenuation, equal-power panning,
//! Doppler, air absorption, occlusion by terrain and walls, and acoustic zones
//! (rooms, halls, caves) with doors (portals) that sound comes through.
//!
//! All of it runs on the engine thread and is pure geometry, so it can be tested
//! without a world: `audio.rs` gathers positions every frame and sends the
//! results to the mixer as `Spatial` targets.

use crate::audio_dsp::Spatial;
use crate::audio_reverb::{self, ReverbParams};
use glam::{DQuat, DVec3};
use serde_json::{json, Value};

pub const SPEED_OF_SOUND: f64 = 343.0;

/// The ears: position (site frame), velocity (m/s) and which way they face.
#[derive(Clone, Copy, Debug, Default)]
pub struct Listener {
    pub pos: DVec3,
    pub vel: DVec3,
    /// degrees; 0 faces -Z (north), 90 faces +X (east)
    pub yaw_deg: f64,
}

impl Listener {
    pub fn right(&self) -> DVec3 {
        let y = self.yaw_deg.to_radians();
        DVec3::new(y.cos(), 0.0, y.sin())
    }
    pub fn forward(&self) -> DVec3 {
        let y = self.yaw_deg.to_radians();
        DVec3::new(y.sin(), 0.0, -y.cos())
    }
}

/// How a sound fades with distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falloff {
    /// full volume up to here (m)
    pub min: f32,
    /// silent from here (m)
    pub max: f32,
    /// 1 = inverse distance; higher fades faster
    pub rolloff: f32,
}

impl Falloff {
    pub const EFFECT: Falloff = Falloff { min: 4.0, max: 400.0, rolloff: 1.0 };
    pub const FOOTSTEP: Falloff = Falloff { min: 1.5, max: 50.0, rolloff: 1.2 };
    pub const VOICE: Falloff = Falloff { min: 1.5, max: 80.0, rolloff: 1.0 };
    pub const ENGINE: Falloff = Falloff { min: 5.0, max: 350.0, rolloff: 1.0 };

    pub fn from_json(v: &Value, base: Falloff) -> Falloff {
        let g = |k: &str, d: f32| v.get(k).and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(d);
        let min = g("min_distance", base.min).clamp(0.1, 1000.0);
        Falloff { min, max: g("max_distance", base.max).clamp(min + 0.1, 20_000.0), rolloff: g("rolloff", base.rolloff).clamp(0.0, 10.0) }
    }

    /// Gain at `d` metres: 1 inside `min`, inverse-distance beyond (scaled by `rolloff`), faded to 0 at `max`.
    pub fn gain(&self, d: f32) -> f32 {
        if d >= self.max {
            return 0.0;
        }
        let g = if d <= self.min { 1.0 } else { self.min / (self.min + self.rolloff * (d - self.min)) };
        // fade out over the last quarter, so nothing pops at the edge
        let edge = ((self.max - d) / (0.25 * self.max)).clamp(0.0, 1.0);
        g * edge * edge * (3.0 - 2.0 * edge)
    }
}

/// Pan (-1 left .. 1 right) of `pos` for the listener, and a factor for sounds behind the head.
pub fn pan(l: &Listener, pos: DVec3) -> (f32, f32) {
    let d = pos - l.pos;
    let h = DVec3::new(d.x, 0.0, d.z);
    let len = d.length();
    if len < 0.3 {
        return (0.0, 1.0);
    }
    let x = d.dot(l.right()) / len;
    let behind = if h.length() > 0.01 { (-h.normalize().dot(l.forward())).max(0.0) } else { 0.0 };
    ((x * 0.95) as f32, behind as f32)
}

/// Doppler playback rate for a source at `pos` moving at `vel`, heard by `l`.
pub fn doppler(l: &Listener, pos: DVec3, vel: DVec3) -> f32 {
    let d = pos - l.pos;
    let len = d.length();
    if len < 0.01 {
        return 1.0;
    }
    let u = d / len; // listener -> source
    let c = SPEED_OF_SOUND;
    // listener moving towards the source raises the pitch; so does the source moving towards the listener
    let vl = l.vel.dot(u).clamp(-c * 0.5, c * 0.5);
    let vs = vel.dot(u).clamp(-c * 0.5, c * 0.5);
    (((c + vl) / (c + vs)) as f32).clamp(0.5, 2.0)
}

/// High frequencies are lost in air: the low-pass cutoff (Hz) after `d` metres. Fits the absorption of
/// ISO 9613-1 at 20 C and 50% humidity (4 kHz loses about 3 dB per 100 m, 1 kHz 0.5): the corner is
/// near 13 kHz after 15 m, 4.4 kHz after 100 m, 1.1 kHz after 500 m and 370 Hz after 1.5 km.
pub fn air_lowpass(d: f32) -> f32 {
    (20_000.0 / (1.0 + d / 28.0)).max(250.0)
}

/// A box that blocks sound (a wall, a building, a rock): centre, half sizes and rotation.
#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub center: DVec3,
    pub half: DVec3,
    pub rot: DQuat,
}

/// Does the segment a-b pass through the box (shrunk a little so grazing does not count)?
pub fn segment_hits(a: DVec3, b: DVec3, o: &Obstacle) -> bool {
    let inv = o.rot.inverse();
    let (pa, pb) = (inv * (a - o.center), inv * (b - o.center));
    // an end inside the box (a source in its own wall, a listener in a hut) does not count as blocked
    let inside = |p: DVec3| (0..3).all(|k| p[k].abs() <= o.half[k]);
    if inside(pa) || inside(pb) {
        return false;
    }
    let d = pb - pa;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..3 {
        let h = (o.half[k] - 0.05).max(0.01);
        if d[k].abs() < 1e-9 {
            if pa[k].abs() > h {
                return false;
            }
            continue;
        }
        let (mut ta, mut tb) = ((-h - pa[k]) / d[k], (h - pa[k]) / d[k]);
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return false;
        }
    }
    t1 > 0.0 && t0 < 1.0
}

/// How deep (m) the ground rises above the line from `a` to `b`, sampled along it (0 = clear).
pub fn terrain_depth(a: DVec3, b: DVec3, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
    let n = 14;
    let mut depth = 0.0f64;
    for i in 1..n {
        let t = i as f64 / n as f64;
        let p = a.lerp(b, t);
        depth = depth.max(ground(p.x, p.z) - p.y);
    }
    depth
}

/// Gain and low-pass for a blocked line: terrain depth (m) and the number of walls crossed.
pub fn occlusion(terrain_depth: f64, walls: usize) -> (f32, f32) {
    let t = if terrain_depth > 0.15 { (0.5 + terrain_depth as f32 / 6.0).min(1.0) } else { 0.0 };
    let s = t + 0.6 * walls.min(4) as f32;
    if s <= 0.0 {
        return (1.0, 20_000.0);
    }
    let gain = (1.0 - 0.55 * s.min(1.0)) * if s > 1.0 { 0.75f32.powf(s - 1.0) } else { 1.0 };
    let lp = (20_000.0 * 0.03f32.powf(s)).max(250.0);
    (gain, lp)
}

// ------------------------------------------------------------------ acoustic zones

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Box { min: DVec3, max: DVec3 },
    Sphere { center: DVec3, radius: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    pub name: String,
    pub position: DVec3,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub name: String,
    /// preset it started from ("custom" when only params were given)
    pub preset: String,
    pub params: ReverbParams,
    pub shape: Shape,
    pub portals: Vec<Portal>,
    /// metres inside the edge over which the room's reverb fades in
    pub blend: f64,
}

impl Zone {
    pub fn contains(&self, p: DVec3) -> bool {
        self.depth(p) >= 0.0
    }

    /// Distance inside the boundary (negative outside).
    pub fn depth(&self, p: DVec3) -> f64 {
        match &self.shape {
            Shape::Box { min, max } => {
                let a = p - *min;
                let b = *max - p;
                a.min(b).min_element()
            }
            Shape::Sphere { center, radius } => radius - (p - *center).length(),
        }
    }

    pub fn volume(&self) -> f64 {
        match &self.shape {
            Shape::Box { min, max } => (*max - *min).abs().element_product(),
            Shape::Sphere { radius, .. } => 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3),
        }
    }

    pub fn to_json(&self) -> Value {
        let v3 = |v: DVec3| json!([(v.x * 100.0).round() / 100.0, (v.y * 100.0).round() / 100.0, (v.z * 100.0).round() / 100.0]);
        let mut j = json!({
            "name": self.name, "preset": self.preset, "params": self.params.to_json(), "blend": self.blend,
            "portals": self.portals.iter().map(|p| json!({"name": p.name, "position": v3(p.position), "open": p.open})).collect::<Vec<_>>(),
        });
        match &self.shape {
            Shape::Box { min, max } => j["box"] = json!({"min": v3(*min), "max": v3(*max)}),
            Shape::Sphere { center, radius } => {
                j["center"] = v3(*center);
                j["radius"] = json!(radius);
            }
        }
        j
    }

    /// From tool parameters or a saved scene.
    pub fn from_json(p: &Value) -> Result<Zone, String> {
        let name = p["name"].as_str().filter(|s| !s.is_empty()).ok_or("name required")?.to_string();
        let preset = p["preset"].as_str().unwrap_or("custom").to_string();
        let base = if preset == "custom" {
            audio_reverb::preset("small_room").unwrap()
        } else {
            audio_reverb::preset(&preset).ok_or_else(|| format!("unknown preset '{preset}': use one of {}", audio_reverb::preset_names().join(", ")))?
        };
        let params = if p["params"].is_object() { ReverbParams::from_json(&p["params"], base) } else { base };
        let v3 = |v: &Value, what: &str| -> Result<DVec3, String> {
            let a = v.as_array().ok_or(format!("{what} must be [x, y, z]"))?;
            let n: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
            if n.len() != 3 {
                return Err(format!("{what} must be [x, y, z]"));
            }
            Ok(DVec3::new(n[0], n[1], n[2]))
        };
        let shape = if p["box"].is_object() {
            let (a, b) = (v3(&p["box"]["min"], "box.min")?, v3(&p["box"]["max"], "box.max")?);
            Shape::Box { min: a.min(b), max: a.max(b) }
        } else if !p["center"].is_null() {
            let r = p["radius"].as_f64().ok_or("radius required with center")?;
            if r <= 0.0 {
                return Err("radius must be positive".into());
            }
            Shape::Sphere { center: v3(&p["center"], "center")?, radius: r }
        } else {
            return Err("give box: {min, max} or center and radius".into());
        };
        let mut portals = vec![];
        if let Some(a) = p["portals"].as_array() {
            for (i, q) in a.iter().enumerate() {
                portals.push(Portal {
                    name: q["name"].as_str().map(|s| s.to_string()).unwrap_or_else(|| format!("door{}", i + 1)),
                    position: v3(&q["position"], "portal position")?,
                    open: q["open"].as_bool().unwrap_or(true),
                });
            }
        }
        if portals.len() > 32 {
            return Err("at most 32 portals per zone".into());
        }
        let blend = p["blend"].as_f64().unwrap_or(1.5).clamp(0.0, 50.0);
        Ok(Zone { name, preset, params, shape, portals, blend })
    }
}

/// The innermost (smallest) zone containing `p`.
pub fn zone_at(zones: &[Zone], p: DVec3) -> Option<usize> {
    zones.iter().enumerate().filter(|(_, z)| z.contains(p)).min_by(|a, b| a.1.volume().total_cmp(&b.1.volume())).map(|(i, _)| i)
}

/// The reverb the listener hears at `p`: the zone's, faded in over its `blend` metres, else `outside`.
pub fn reverb_at(zones: &[Zone], p: DVec3, outside: ReverbParams) -> (ReverbParams, Option<usize>) {
    match zone_at(zones, p) {
        Some(i) => {
            let z = &zones[i];
            let w = if z.blend <= 0.0 { 1.0 } else { (z.depth(p) / z.blend).clamp(0.0, 1.0) as f32 };
            (outside.lerp(z.params, w), Some(i))
        }
        None => (outside, None),
    }
}

/// How a sound gets from a source to the listener between zones.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// where it seems to come from (the last door on the way, at the path's length)
    pub pos: DVec3,
    pub gain: f32,
    pub lowpass: f32,
    /// the doors it came through
    pub via: Vec<String>,
    /// blocked by closed doors (heard through the walls)
    pub muffled: bool,
}

/// Route a sound at `src` to the listener at `lis` through the zones' open doors.
pub fn propagate(zones: &[Zone], lis: DVec3, src: DVec3) -> Path {
    let zl = zone_at(zones, lis);
    let zs = zone_at(zones, src);
    let direct = Path { pos: src, gain: 1.0, lowpass: 20_000.0, via: vec![], muffled: false };
    if zl == zs {
        return direct;
    }
    // doors out of the source's zone and into the listener's zone
    let exits: Vec<Option<&Portal>> = match zs {
        Some(i) => zones[i].portals.iter().filter(|p| p.open).map(Some).collect(),
        None => vec![None],
    };
    let entries: Vec<Option<&Portal>> = match zl {
        Some(i) => zones[i].portals.iter().filter(|p| p.open).map(Some).collect(),
        None => vec![None],
    };
    let mut best: Option<(f64, DVec3, Vec<String>)> = None;
    for e in &exits {
        for n in &entries {
            let mut at = src;
            let mut len = 0.0;
            let mut via = vec![];
            for p in [e, n].into_iter().flatten() {
                // one shared door (zone inside zone) is passed once
                if via.contains(&p.name) && (p.position - at).length() < 0.01 {
                    continue;
                }
                len += (p.position - at).length();
                at = p.position;
                via.push(p.name.clone());
            }
            len += (lis - at).length();
            if best.as_ref().is_none_or(|b| len < b.0) {
                best = Some((len, at, via));
            }
        }
    }
    match best {
        Some((len, at, via)) if !via.is_empty() => {
            let dir = (at - lis).normalize_or_zero();
            let pos = if dir == DVec3::ZERO { src } else { lis + dir * len };
            let n = via.len() as i32;
            Path { pos, gain: 0.6f32.powi(n), lowpass: 7_000.0 / n as f32, via, muffled: false }
        }
        _ => {
            // no open door: heard through the walls
            let has_doors = zs.is_some_and(|i| !zones[i].portals.is_empty()) || zl.is_some_and(|i| !zones[i].portals.is_empty());
            let (gain, lowpass) = if has_doors { (0.2, 450.0) } else { (0.12, 320.0) };
            Path { pos: src, gain, lowpass, via: vec![], muffled: true }
        }
    }
}

/// The outdoor reverb from the surroundings: under water, among tall buildings, in forest, or open.
pub fn outdoor_preset(forest: f32, tall_neighbours: usize, underwater: bool) -> &'static str {
    if underwater {
        "underwater"
    } else if tall_neighbours >= 4 {
        "street_canyon"
    } else if forest > 0.45 {
        "forest"
    } else {
        "outdoor_open"
    }
}

/// Everything about one source, for the mixer.
pub fn spatialize(l: &Listener, vel: DVec3, f: &Falloff, volume: f32, occl: (f32, f32), path: &Path, room_send: f32) -> Spatial {
    let heard_at = path.pos;
    let d = (heard_at - l.pos).length() as f32;
    let (p, behind) = pan(l, heard_at);
    let mut g = f.gain(d) * volume * occl.0 * path.gain;
    // the head shades sounds from behind a little
    g *= 1.0 - 0.15 * behind;
    let lp = air_lowpass(d).min(occl.1).min(path.lowpass).min(20_000.0 - 8_000.0 * behind);
    // further sounds are more reverberant (less direct sound, the same room)
    let send = room_send * (0.25 + 0.75 * (d / (f.min * 8.0)).clamp(0.0, 1.0));
    Spatial { gain: g, pan: p, rate: doppler(l, heard_at, vel), lowpass: lp, send }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    #[test]
    fn audio_spatial_falloff() {
        let f = Falloff { min: 2.0, max: 100.0, rolloff: 1.0 };
        assert_eq!(f.gain(1.0), 1.0);
        assert!((f.gain(4.0) - 0.5).abs() < 1e-3);
        assert!(f.gain(50.0) < f.gain(20.0));
        assert_eq!(f.gain(100.0), 0.0);
        let steep = Falloff { rolloff: 3.0, ..f };
        assert!(steep.gain(20.0) < f.gain(20.0));
    }

    #[test]
    fn audio_spatial_pan_follows_yaw() {
        let l = Listener { yaw_deg: 0.0, ..Default::default() };
        assert!(pan(&l, at(10.0, 0.0, 0.0)).0 > 0.9, "east is right when facing north");
        assert!(pan(&l, at(-10.0, 0.0, 0.0)).0 < -0.9);
        let l = Listener { yaw_deg: 90.0, ..Default::default() };
        assert!(pan(&l, at(0.0, 0.0, 10.0)).0 > 0.9, "south is right when facing east");
        assert!(pan(&l, at(-10.0, 0.0, 0.0)).1 > 0.9, "west is behind when facing east");
    }

    #[test]
    fn audio_spatial_doppler_raises_pitch_approaching() {
        let l = Listener::default();
        let towards = doppler(&l, at(100.0, 0.0, 0.0), at(-30.0, 0.0, 0.0));
        let away = doppler(&l, at(100.0, 0.0, 0.0), at(30.0, 0.0, 0.0));
        assert!((towards - 343.0 / 313.0).abs() < 1e-3, "{towards}");
        assert!(away < 1.0 && towards > 1.0);
        let moving = Listener { vel: at(30.0, 0.0, 0.0), ..l };
        assert!(doppler(&moving, at(100.0, 0.0, 0.0), DVec3::ZERO) > 1.05);
        assert_eq!(doppler(&l, at(0.0, 0.0, 100.0), at(30.0, 0.0, 0.0)), 1.0, "passing across: no shift");
    }

    #[test]
    fn audio_spatial_occlusion_by_terrain_and_walls() {
        let hill = |x: f64, _z: f64| if (x - 50.0).abs() < 10.0 { 20.0 } else { 0.0 };
        let d = terrain_depth(at(0.0, 2.0, 0.0), at(100.0, 2.0, 0.0), &hill);
        assert!(d > 15.0);
        assert!(terrain_depth(at(0.0, 30.0, 0.0), at(100.0, 30.0, 0.0), &hill) <= 0.0, "over the hill");
        let wall = Obstacle { center: at(5.0, 1.5, 0.0), half: at(0.2, 1.5, 4.0), rot: DQuat::IDENTITY };
        assert!(segment_hits(at(0.0, 1.6, 0.0), at(10.0, 1.6, 0.0), &wall));
        assert!(!segment_hits(at(0.0, 4.0, 0.0), at(10.0, 4.0, 0.0), &wall), "over the wall");
        assert!(!segment_hits(at(0.0, 1.6, 6.0), at(10.0, 1.6, 6.0), &wall), "beside it");
        let turned = Obstacle { rot: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2), ..wall };
        assert!(segment_hits(at(5.0, 1.6, -10.0), at(5.0, 1.6, 10.0), &turned));
        assert!(!segment_hits(at(0.0, 1.6, 1.0), at(10.0, 1.6, 1.0), &turned));
        let (g0, lp0) = occlusion(0.0, 0);
        let (g1, lp1) = occlusion(0.0, 1);
        let (g2, lp2) = occlusion(10.0, 0);
        assert_eq!((g0, lp0), (1.0, 20_000.0));
        assert!(g1 < 1.0 && lp1 < 5_000.0 && g2 < g1 && lp2 < lp1, "{g1} {lp1} {g2} {lp2}");
    }

    fn room(open: bool) -> Zone {
        Zone::from_json(&json!({"name": "hall", "preset": "hall", "box": {"min": [0, 0, 0], "max": [20, 6, 20]}, "portals": [{"position": [20, 1, 10], "open": open}]})).unwrap()
    }

    #[test]
    fn audio_spatial_sound_comes_through_the_door() {
        let zones = vec![room(true)];
        // listener outside to the east, source inside the hall
        let lis = at(40.0, 1.0, 10.0);
        let p = propagate(&zones, lis, at(5.0, 1.0, 2.0));
        assert_eq!(p.via, vec!["door1".to_string()]);
        assert!(!p.muffled && p.gain < 1.0);
        // it seems to come from the door's direction, at the path's length
        assert!((p.pos - lis).normalize().dot((at(20.0, 1.0, 10.0) - lis).normalize()) > 0.999);
        assert!((p.pos - lis).length() > 35.0);
        // closed: muffled, from the source itself
        let shut = propagate(&[room(false)], lis, at(5.0, 1.0, 2.0));
        assert!(shut.muffled && shut.gain < p.gain && shut.lowpass < p.lowpass);
        // same zone: direct
        assert_eq!(propagate(&zones, at(2.0, 1.0, 2.0), at(5.0, 1.0, 2.0)).gain, 1.0);
    }

    #[test]
    fn audio_spatial_zones_blend_reverb() {
        let zones = vec![room(true)];
        let out = audio_reverb::preset("outdoor_open").unwrap();
        let (r, z) = reverb_at(&zones, at(10.0, 3.0, 10.0), out);
        assert_eq!(z, Some(0));
        assert_eq!(r, audio_reverb::preset("hall").unwrap());
        let (edge, _) = reverb_at(&zones, at(0.5, 3.0, 10.0), out);
        assert!(edge.decay > out.decay && edge.decay < 2.4);
        assert_eq!(reverb_at(&zones, at(-5.0, 3.0, 10.0), out).1, None);
        // round trip
        assert_eq!(Zone::from_json(&zones[0].to_json()).unwrap(), zones[0]);
        assert!(Zone::from_json(&json!({"name": "x", "preset": "nope", "center": [0, 0, 0], "radius": 3})).is_err());
        assert_eq!(outdoor_preset(0.8, 0, false), "forest");
        assert_eq!(outdoor_preset(0.1, 6, false), "street_canyon");
    }
}
