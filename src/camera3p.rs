//! The third-person camera: a spring arm behind the character's shoulder that orbits with the mouse or the
//! right stick, pulls in when the ground, a tree trunk, a rock or an entity gets between it and the character,
//! and eases back out when the way is clear. Aiming brings it closer over the shoulder with a narrower field
//! of view; sprinting widens the view a little.
//!
//! Every smoothed quantity uses an exact critically damped spring (`Spring`), so the camera behaves the same
//! at 30 or 240 frames a second and never overshoots. The horizontal position follows the character exactly
//! (no lag, so no jitter at speed); only its height is smoothed, which hides steps and the bob of landing.
//!
//! So that it does not jump about: feelers to both sides of the boom see a wall coming and shorten the boom before
//! it hits; something thin (a trunk, a post) passing between for a moment does not pull the camera in; at a sprint the
//! view leads the character the way it runs; on the way down a slope it rises, to see over the ground behind.
//!
//! The world is reached only through two closures (`blocked`, `clamp`), so the maths is tested here without a
//! planet. `character::tick` gives them the terrain, the water surface, trunks, rocks and entities.

use glam::DVec3;

/// A critically damped spring: `x` follows a target with velocity `v`, arriving in about `smooth` seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub x: f64,
    pub v: f64,
}

impl Spring {
    pub fn at(x: f64) -> Spring {
        Spring { x, v: 0.0 }
    }

    /// Advance by `dt` towards `target`. Exact for any dt (the closed form of a critically damped oscillator
    /// with angular frequency 2/smooth), so large or uneven frame times neither explode nor jitter.
    pub fn step(&mut self, target: f64, smooth: f64, dt: f64) -> f64 {
        if smooth <= 1e-6 || !dt.is_finite() {
            *self = Spring::at(target);
            return target;
        }
        let w = 2.0 / smooth;
        let x0 = self.x - target;
        let e = (-w * dt).exp();
        let temp = (self.v + w * x0) * dt;
        self.v = (self.v - w * temp) * e;
        self.x = target + (x0 + temp) * e;
        self.x
    }

    pub fn snap(&mut self, x: f64) {
        *self = Spring::at(x);
    }
}

/// Tunables, from the `cam_*` settings.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// metres from the pivot (the character's head) back to the camera
    pub distance: f64,
    /// pivot height above the feet, as a fraction of the character's eye height
    pub height: f64,
    /// metres to the side of the head (positive = camera over the right shoulder)
    pub shoulder: f64,
    pub aim_distance: f64,
    pub aim_shoulder: f64,
    /// vertical field of view, degrees
    pub fov: f64,
    pub aim_fov: f64,
    /// extra degrees of field of view at full sprint
    pub sprint_fov: f64,
    /// seconds the camera takes to settle (height, shoulder, field of view)
    pub smooth: f64,
    /// pull the camera in when something blocks the view of the character
    pub collision: bool,
    /// radius the camera keeps from what it collides with, metres
    pub radius: f64,
    /// how far the view leads the character at full sprint, metres
    pub lead: f64,
    /// 0..1: how much the camera moves like one held in the hand
    pub handheld: f64,
}

impl Default for Params {
    fn default() -> Self {
        Params { distance: 3.4, height: 0.95, shoulder: 0.55, aim_distance: 1.9, aim_shoulder: 0.75, fov: 70.0, aim_fov: 50.0, sprint_fov: 6.0, smooth: 0.12, collision: true, radius: 0.22, lead: 0.45, handheld: 0.0 }
    }
}

/// What the rig is told about the character this frame (body frame, metres).
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// feet
    pub feet: DVec3,
    pub up: DVec3,
    /// camera yaw and pitch: the horizontal look direction and the pitch in radians
    pub heading: DVec3,
    pub pitch: f64,
    /// eye height of the character (crouching lowers it)
    pub eye_height: f64,
    /// aiming (0 or 1)
    pub aim: bool,
    /// 0..1: how close to full sprint the character is moving
    pub sprint: f64,
    /// +1 right shoulder, -1 left
    pub side: f64,
    /// horizontal velocity, m/s
    pub vel: DVec3,
    /// rise over run of the ground along the way it goes (+ uphill)
    pub grade: f64,
}

/// The rig's state between frames and its result.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    /// boom length now
    pub dist: Spring,
    pub shoulder: Spring,
    pub fov: Spring,
    pub aim: Spring,
    /// altitude of the feet as the camera follows it (smoothed)
    pub alt: Spring,
    pub last_feet: Option<DVec3>,
    /// what the feelers beside the boom found (fraction of the boom that is free): 15 and 35 degrees left, right
    feelers: [f64; 4],
    /// the feeler to look with next, and frames since the last reset
    turn: usize,
    /// boom length the feelers ask for (a fraction)
    near: Spring,
    last_heading: Option<DVec3>,
    /// how fast the camera turns about up, rad/s (+ to the left)
    spin: Spring,
    /// seconds something thin has been in the way
    hidden: f64,
    /// how far the pivot leads the character: to the right, ahead (metres)
    lead: [Spring; 2],
    lift: Spring,
    /// clock of the hand's movement, seconds
    clock: f64,
    /// result: where the camera is and where it looks, and its field of view (degrees)
    pub eye: DVec3,
    pub look: DVec3,
    pub fov_deg: f32,
    /// something is between the camera and the character this frame (the boom is pulled in)
    pub blocked: bool,
    pub valid: bool,
}

/// Sample step along the boom, metres.
const STEP: f64 = 0.15;
/// The camera never comes closer to the pivot than this.
pub const MIN_DIST: f64 = 0.35;

/// How far (up to `max`) the camera can go from `from` along unit `dir` before `blocked` says a point is
/// inside something. The point found keeps `radius` of clearance: it stops `radius` short of the first
/// blocked sample. Never less than `MIN_DIST`.
pub fn clearance(from: DVec3, dir: DVec3, max: f64, radius: f64, blocked: &dyn Fn(DVec3) -> bool) -> f64 {
    clearance_min(from, dir, max, radius, MIN_DIST, blocked)
}

/// `clearance` with its own minimum.
pub fn clearance_min(from: DVec3, dir: DVec3, max: f64, radius: f64, min: f64, blocked: &dyn Fn(DVec3) -> bool) -> f64 {
    let n = ((max / STEP).ceil() as usize).clamp(1, 200);
    for i in 1..=n {
        let d = max * i as f64 / n as f64;
        if blocked(from + dir * (d + radius)) {
            let prev = max * (i - 1) as f64 / n as f64;
            return prev.max(min).min(max);
        }
    }
    max
}

/// Is what blocks the boom thin (less than `max` metres along it), with free air from there on to the camera?
fn thin(from: DVec3, dir: DVec3, len: f64, radius: f64, max: f64, blocked: &dyn Fn(DVec3) -> bool) -> bool {
    let n = ((len / STEP).ceil() as usize).clamp(1, 200);
    let hit = |i: usize| blocked(from + dir * (len * i as f64 / n as f64 + radius));
    let Some(a) = (1..=n).find(|&i| hit(i)) else { return true };
    let Some(b) = (a + 1..=n).find(|&i| !hit(i)) else { return false };
    let step = len / n as f64;
    // (the camera itself needs a little room behind it)
    (b - a) as f64 * step <= max && (n - b) as f64 * step >= 0.4 && (b..=n).all(|i| !hit(i)) && !blocked(from + dir * (len + radius + 0.2))
}

/// Seconds a thin thing may hide the character before the camera comes in front of it.
const HIDDEN: f64 = 0.35;
/// The feelers beside the boom: angle (radians) and how much of what they find counts.
const FEELERS: [(f64, f64); 4] = [(0.26, 0.6), (-0.26, 0.6), (0.6, 0.3), (-0.6, 0.3)];

impl Rig {
    /// Forget the past: the next update puts the camera where it belongs at once (after a teleport, leaving a
    /// vehicle, switching from first person).
    pub fn reset(&mut self) {
        self.valid = false;
        self.last_feet = None;
    }

    /// One frame. `blocked(p)` says a camera at p would be inside the ground, a trunk, a rock or an entity;
    /// `clamp(p)` moves a finished camera position out of the ground and off the water surface.
    pub fn update(&mut self, t: &Target, p: &Params, dt: f64, blocked: &dyn Fn(DVec3) -> bool, clamp: &dyn Fn(DVec3) -> DVec3) {
        let up = t.up;
        let feet_alt = t.feet.length();
        // a jump of more than 15 m in one frame is a teleport: start over there
        let teleported = self.last_feet.is_none_or(|l| l.distance(t.feet) > 15.0);
        self.last_feet = Some(t.feet);
        let aim_t = if t.aim { 1.0 } else { 0.0 };
        let want_dist = p.distance + (p.aim_distance - p.distance) * self.aim.x.clamp(0.0, 1.0);
        let want_sh = t.side * (p.shoulder + (p.aim_shoulder - p.shoulder) * self.aim.x.clamp(0.0, 1.0));
        let want_fov = p.fov + (p.aim_fov - p.fov) * self.aim.x.clamp(0.0, 1.0) + p.sprint_fov * t.sprint.clamp(0.0, 1.0) * (1.0 - self.aim.x.clamp(0.0, 1.0));
        if !self.valid || teleported {
            self.aim.snap(aim_t);
            self.shoulder.snap(want_sh);
            self.fov.snap(want_fov);
            self.alt.snap(feet_alt);
            self.dist.snap(want_dist);
            self.feelers = [1.0; 4];
            self.near.snap(1.0);
            self.spin.snap(0.0);
            self.last_heading = None;
            self.hidden = 0.0;
            self.lead = Default::default();
            self.lift.snap(0.0);
        } else {
            self.aim.step(aim_t, 0.07, dt);
            self.shoulder.step(want_sh, p.smooth * 1.5, dt);
            self.fov.step(want_fov, p.smooth * 2.0, dt);
            self.alt.step(feet_alt, p.smooth, dt);
            // (never let the height lag more than half a metre: a long fall should not leave the camera behind)
            self.alt.x = self.alt.x.clamp(feet_alt - 0.5, feet_alt + 0.5);
        }
        let feet = t.feet + up * (self.alt.x - feet_alt);
        let heading = (t.heading - up * t.heading.dot(up)).normalize_or(up.any_orthonormal_vector());
        let right = heading.cross(up);
        let free_view = 1.0 - self.aim.x.clamp(0.0, 1.0);
        // sprinting: the view leads the way (most of it sideways; straight ahead the character draws off a little)
        let way = t.vel.normalize_or_zero() * (p.lead * t.sprint.clamp(0.0, 1.0) * free_view);
        self.lead[0].step(way.dot(right), 0.5, dt);
        self.lead[1].step(way.dot(heading) * -0.6, 0.5, dt);
        // downhill the ground behind is higher than the character: look over it
        let down = (-t.grade * t.vel.dot(heading).signum()).clamp(0.0, 0.8);
        self.lift.step(if t.vel.length_squared() > 0.25 { down * 0.5 } else { self.lift.x } * free_view, 0.6, dt);
        let pivot = feet + up * (t.eye_height * p.height + self.lift.x);
        let fwd = heading * t.pitch.cos() + up * t.pitch.sin();
        // the shoulder offset is a short boom of its own: a wall beside the head shortens it
        let sh = self.shoulder.x + self.lead[0].x;
        let sh_dir = if sh >= 0.0 { right } else { -right };
        let sh_len = if p.collision && sh.abs() > 1e-3 { clearance_min(pivot, sh_dir, sh.abs(), p.radius, 0.0, blocked) } else { sh.abs() };
        let base = pivot + sh_dir * sh_len;
        let want_dist = want_dist - self.lead[1].x;
        let mut free = if p.collision { clearance(base, -fwd, want_dist, p.radius, blocked) } else { want_dist };
        self.blocked = free < want_dist - 1e-6;
        // something thin going by between the camera and the character: wait for it to pass
        if self.blocked && self.valid && !teleported && self.hidden < HIDDEN && self.dist.x > free && thin(base, -fwd, self.dist.x, p.radius, 0.75, blocked) {
            self.hidden += dt;
            free = self.dist.x;
        } else if !self.blocked {
            self.hidden = 0.0;
        } else {
            self.hidden = HIDDEN;
        }
        // the feelers, one a frame: a boom about to swing or run into a wall shortens beforehand
        let spin = self.last_heading.map_or(0.0, |l| l.cross(heading).dot(up).clamp(-1.0, 1.0).asin() / dt.max(1e-4));
        self.last_heading = Some(heading);
        self.spin.step(spin.clamp(-8.0, 8.0), 0.08, dt);
        if p.collision {
            let i = self.turn % 4;
            let (angle, _) = FEELERS[i];
            let dir = glam::DQuat::from_axis_angle(up, angle) * -fwd;
            self.feelers[i] = if self.blocked { 1.0 } else { clearance_min(base, dir, want_dist, p.radius, 0.0, blocked) / want_dist.max(1e-6) };
            self.turn += 1;
            let mut near: f64 = 1.0;
            for (f, (angle, w)) in self.feelers.iter().zip(FEELERS) {
                // (turning that way within a quarter of a second counts fully, turning away hardly)
                let toward = (self.spin.x * 0.25 / angle).clamp(-1.0, 1.0);
                near = near.min(1.0 - (1.0 - f) * (w * 0.5 * (1.0 + toward) + toward.max(0.0) * 0.4).min(1.0));
            }
            self.near.step(near.max(0.45), 0.3, dt);
            free = free.min(want_dist * self.near.x.clamp(0.0, 1.0)).max(MIN_DIST.min(free));
        }
        if free < self.dist.x {
            // pull in at once (never show the inside of a trunk), then ease back out
            self.dist.snap(free);
        } else {
            self.dist.step(free, 0.35, dt);
            self.dist.x = self.dist.x.min(free);
        }
        let eye = clamp(base - fwd * self.dist.x);
        self.eye = eye;
        // look along the camera's own direction (the crosshair is what the camera's centre sees)
        self.look = fwd;
        if p.handheld > 0.0 {
            self.clock += dt;
            let w = |f: f64, o: f64| (self.clock * f + o).sin() * 0.6 + (self.clock * f * 2.3 + o * 1.7).sin() * 0.4;
            let a = 0.012 * p.handheld * (1.0 - 0.8 * self.aim.x.clamp(0.0, 1.0)) * (1.0 + t.sprint);
            self.look = (fwd + right * (w(0.9, 0.0) * a) + right.cross(fwd) * (w(1.3, 2.0) * a * 0.7)).normalize();
        }
        self.fov_deg = self.fov.x as f32;
        self.valid = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_is_critically_damped_and_frame_rate_independent() {
        // converges without overshoot
        let mut s = Spring::at(0.0);
        let mut max: f64 = 0.0;
        for _ in 0..600 {
            max = max.max(s.step(1.0, 0.2, 1.0 / 60.0));
        }
        assert!((s.x - 1.0).abs() < 1e-6, "arrived: {}", s.x);
        assert!(max <= 1.0 + 1e-9, "no overshoot: {max}");
        // about `smooth` seconds to get most of the way
        let mut s = Spring::at(0.0);
        for _ in 0..12 {
            s.step(1.0, 0.2, 1.0 / 60.0);
        }
        assert!(s.x > 0.5 && s.x < 0.95, "after 0.2 s: {}", s.x);
        // 30, 60 and 240 fps agree (the closed form is exact for a constant target)
        let run = |fps: usize| {
            let mut s = Spring::at(0.0);
            for _ in 0..fps / 2 {
                s.step(1.0, 0.15, 1.0 / fps as f64);
            }
            s.x
        };
        assert!((run(30) - run(240)).abs() < 1e-9 && (run(60) - run(240)).abs() < 1e-9, "{} {} {}", run(30), run(60), run(240));
        // a huge frame time does not explode
        let mut s = Spring { x: 0.0, v: 50.0 };
        s.step(1.0, 0.1, 10.0);
        assert!((s.x - 1.0).abs() < 1e-3 && s.v.abs() < 1e-3);
        // a moving target is followed with a steady lag, not a wobble
        let mut s = Spring::at(0.0);
        let mut prev_lag = f64::MAX;
        for i in 1..=600 {
            let target = i as f64 / 60.0 * 10.0;
            s.step(target, 0.1, 1.0 / 60.0);
            let lag = target - s.x;
            if i > 120 {
                assert!((lag - prev_lag).abs() < 1e-6, "steady lag");
            }
            prev_lag = lag;
        }
    }

    #[test]
    fn clearance_stops_short_of_a_wall() {
        // a wall at x = 2: the camera boom along +x from the origin stops a radius short of it
        let wall = |p: DVec3| p.x > 2.0;
        let d = clearance(DVec3::ZERO, DVec3::X, 4.0, 0.2, &wall);
        assert!(d < 1.8 + 1e-9 && d > 1.5, "{d}");
        // free: the full length
        assert_eq!(clearance(DVec3::ZERO, DVec3::X, 4.0, 0.2, &|_| false), 4.0);
        // blocked right at the start: the minimum
        assert_eq!(clearance(DVec3::ZERO, DVec3::X, 4.0, 0.2, &|_| true), MIN_DIST);
    }

    fn target() -> Target {
        Target { feet: DVec3::new(0.0, 1000.0, 0.0), up: DVec3::Y, heading: -DVec3::Z, pitch: 0.0, eye_height: 1.72, aim: false, sprint: 0.0, side: 1.0, vel: DVec3::ZERO, grade: 0.0 }
    }

    #[test]
    fn camera_sits_behind_and_over_the_shoulder() {
        let p = Params::default();
        let mut r = Rig::default();
        let t = target();
        r.update(&t, &p, 1.0 / 60.0, &|_| false, &|x| x);
        // looking north (-Z): the camera is south of the character (+Z), right shoulder is east (+X)
        assert!((r.eye.z - p.distance).abs() < 1e-6, "{:?}", r.eye);
        assert!((r.eye.x - p.shoulder).abs() < 1e-6);
        assert!((r.eye.y - (1000.0 + 1.72 * p.height)).abs() < 1e-6);
        assert!((r.look - -DVec3::Z).length() < 1e-9);
        assert!((r.fov_deg as f64 - p.fov).abs() < 1e-4);
        // looking down orbits the camera up behind the head
        let t2 = Target { pitch: -0.6, ..t };
        r.update(&t2, &p, 1.0 / 60.0, &|_| false, &|x| x);
        assert!(r.eye.y > 1000.0 + 1.72 * p.height + 1.0, "{:?}", r.eye);
    }

    #[test]
    fn pulls_in_at_once_and_recovers_smoothly() {
        let p = Params::default();
        let mut r = Rig::default();
        let t = target();
        let dt = 1.0 / 60.0;
        r.update(&t, &p, dt, &|_| false, &|x| x);
        // a tree trunk appears 1.5 m behind the camera's pivot
        let trunk = |q: DVec3| q.z > 1.5 && q.z < 2.5 && q.x.abs() < 3.0;
        r.update(&t, &p, dt, &trunk, &|x| x);
        assert!(r.blocked);
        assert!(r.eye.z < 1.5 - p.radius + 1e-6, "pulled in front of the trunk in one frame: {:?}", r.eye);
        assert!(r.dist.x >= MIN_DIST);
        // the trunk goes away: the boom eases back out without jumping, and gets there
        let mut prev = r.dist.x;
        for i in 0..240 {
            r.update(&t, &p, dt, &|_| false, &|x| x);
            assert!(r.dist.x >= prev - 1e-9, "monotone");
            assert!(r.dist.x - prev < 0.25, "no jump: frame {i} moved {}", r.dist.x - prev);
            prev = r.dist.x;
        }
        assert!((r.dist.x - p.distance).abs() < 0.01, "recovered: {}", r.dist.x);
    }

    /// Turning towards a wall beside the boom: the boom has shortened before it gets there, so nothing jumps.
    #[test]
    fn feelers_see_a_wall_coming() {
        let p = Params::default();
        let dt = 1.0 / 60.0;
        // a wall 2 m to the west of the character; the camera swings from the south round to the west
        let wall = |q: DVec3| q.x < -2.0;
        let worst = |feel: bool| {
            let mut r = Rig::default();
            let mut t = target();
            let mut worst: f64 = 0.0;
            for i in 0..90 {
                t.heading = glam::DQuat::from_rotation_y(-1.5 * i as f64 * dt) * -DVec3::Z;
                if !feel {
                    r.feelers = [1.0; 4];
                }
                let before = r.dist.x;
                r.update(&t, &p, dt, &wall, &|x| x);
                if !feel {
                    r.near.snap(1.0);
                }
                assert!(!wall(r.eye), "never inside the wall");
                if i > 0 {
                    worst = worst.max(before - r.dist.x);
                }
            }
            worst
        };
        let (with, without) = (worst(true), worst(false));
        assert!(with < 0.16, "the boom moves at most {with} m in a frame ({without} without feelers)");
    }

    /// A trunk passing between the camera and a running character does not pull the camera in; one that stays does.
    #[test]
    fn a_trunk_going_by_is_let_pass() {
        let p = Params::default();
        let dt = 1.0 / 60.0;
        let run = |speed: f64| {
            let mut r = Rig::default();
            let mut t = target();
            let mut least: f64 = 9.0;
            for i in 0..120 {
                t.feet.x = -1.0 + speed * i as f64 * dt;
                t.vel = DVec3::X * speed;
                let trunk = |q: DVec3| DVec3::new(q.x - 0.55, 0.0, q.z - 1.6).length() < 0.25;
                r.update(&t, &p, dt, &trunk, &|x| x);
                least = least.min(r.dist.x);
            }
            least
        };
        assert!(run(5.0) > p.distance * 0.65, "a trunk going by: {}", run(5.0));
        assert!(run(1.0) < 1.6, "a trunk that stays: {}", run(1.0));
    }

    #[test]
    fn sprinting_leads_and_hands_shake_a_little() {
        let p = Params { handheld: 1.0, ..Params::default() };
        let mut r = Rig::default();
        let mut t = Target { sprint: 1.0, vel: DVec3::X * 7.0, ..target() };
        let mut most: f64 = 0.0;
        for i in 0..240 {
            t.feet = DVec3::new(7.0 * i as f64 / 60.0, 1000.0, 0.0);
            r.update(&t, &p, 1.0 / 60.0, &|_| false, &|x| x);
            most = most.max(r.look.angle_between(-DVec3::Z));
        }
        // running to the right: the camera is further to the right than its shoulder
        assert!((r.eye.x - t.feet.x - p.shoulder - p.lead).abs() < 0.02, "{:?}", r.eye - t.feet);
        assert!(most > 0.004 && most < 0.05, "{most}");
        // still, and downhill the pivot is higher
        t.vel = -DVec3::Z * 4.0;
        t.grade = -0.4;
        t.sprint = 0.0;
        for _ in 0..240 {
            r.update(&t, &p, 1.0 / 60.0, &|_| false, &|x| x);
        }
        assert!((r.eye.y - 1000.0 - 1.72 * p.height - 0.2).abs() < 0.02, "{:?}", r.eye);
    }

    #[test]
    fn aiming_comes_closer_with_a_narrower_view() {
        let p = Params::default();
        let mut r = Rig::default();
        let t = target();
        r.update(&t, &p, 1.0 / 60.0, &|_| false, &|x| x);
        let aim = Target { aim: true, ..t };
        for _ in 0..90 {
            r.update(&aim, &p, 1.0 / 60.0, &|_| false, &|x| x);
        }
        assert!((r.dist.x - p.aim_distance).abs() < 0.02, "{}", r.dist.x);
        assert!((r.fov_deg as f64 - p.aim_fov).abs() < 0.2);
        // sprinting widens the view a little (not while aiming)
        let sprint = Target { sprint: 1.0, ..t };
        for _ in 0..120 {
            r.update(&sprint, &p, 1.0 / 60.0, &|_| false, &|x| x);
        }
        assert!((r.fov_deg as f64 - (p.fov + p.sprint_fov)).abs() < 0.2, "{}", r.fov_deg);
        // shoulder swap glides across
        let left = Target { side: -1.0, ..t };
        r.update(&left, &p, 1.0 / 60.0, &|_| false, &|x| x);
        assert!(r.shoulder.x > -p.shoulder + 0.05, "not a jump cut");
        for _ in 0..120 {
            r.update(&left, &p, 1.0 / 60.0, &|_| false, &|x| x);
        }
        assert!((r.eye.x + p.shoulder).abs() < 0.01, "{:?}", r.eye);
    }

    #[test]
    fn no_jitter_at_high_speed() {
        // the character runs at 60 m/s (a car's speed) with uneven frame times: the camera keeps exactly the same
        // horizontal offset from it every frame
        let p = Params::default();
        let mut r = Rig::default();
        let mut t = target();
        let mut time = 0.0;
        for i in 0..600 {
            let dt = if i % 3 == 0 { 1.0 / 30.0 } else { 1.0 / 144.0 };
            time += dt;
            t.feet = DVec3::new(0.0, 1000.0, -60.0 * time);
            r.update(&t, &p, dt, &|_| false, &|x| x);
            let off = r.eye - t.feet;
            assert!((off.z - p.distance).abs() < 1e-6 && (off.x - p.shoulder).abs() < 1e-6, "frame {i}: {off:?}");
        }
    }

    #[test]
    fn the_clamp_keeps_it_out_of_the_ground() {
        let p = Params::default();
        let mut r = Rig::default();
        let t = Target { pitch: 1.2, ..target() };
        // looking up: the boom goes down behind the character, into the ground at y = 1000
        let ground = |q: DVec3| DVec3::new(q.x, q.y.max(1000.3), q.z);
        r.update(&t, &p, 1.0 / 60.0, &|_| false, &ground);
        assert!(r.eye.y >= 1000.3 - 1e-9);
    }
}
