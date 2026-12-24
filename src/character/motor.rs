//! The third-person locomotion motor: what the walking character does with the sticks on the ground and in
//! the air. `player.rs` keeps doing the physics it always did (gravity, water, collisions with trunks, rocks
//! and entities, standing on the terrain); when `Player::motor` is set it asks this motor for the horizontal
//! velocity, for jumps (with coyote time and a jump buffer), for the slope limit and how far to snap down to
//! the ground. Without a motor (first person) the old walk is unchanged.
//!
//! Everything here is plain maths on vectors so it can be tested without a planet.

use glam::DVec3;

/// Standing or crouched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stance {
    #[default]
    Stand,
    Crouch,
}

/// Tunables, from the `char_*` settings.
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    /// m/s with the `walk` action held (or a lightly pushed stick)
    pub walk: f64,
    /// m/s: the default pace
    pub run: f64,
    /// m/s with `sprint` (or `run`) held
    pub sprint: f64,
    /// m/s crouched
    pub crouch: f64,
    /// m/s: the most while aiming, at any pace (0 = no limit)
    pub aim: f64,
    /// m/s^2 speeding up on the ground
    pub accel: f64,
    /// m/s^2 slowing down on the ground (letting go of the stick, or turning hard)
    pub decel: f64,
    /// fraction of `accel` the character has in the air (0 = none, 1 = as on the ground)
    pub air_control: f64,
    /// m/s straight up when jumping
    pub jump_speed: f64,
    /// seconds after walking off an edge in which a jump still works
    pub coyote: f64,
    /// seconds a jump pressed just before landing is remembered
    pub buffer: f64,
    /// steepest walkable slope, degrees; steeper ground slides the character down
    pub slope_limit_deg: f64,
    /// how far the character is pulled down to the ground walking down slopes and steps, metres
    pub snap: f64,
    /// eye height standing and crouched, metres
    pub stand_height: f32,
    pub crouch_height: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            walk: 1.7,
            run: 4.2,
            sprint: 7.0,
            crouch: 1.6,
            aim: 2.6,
            accel: 18.0,
            decel: 22.0,
            air_control: 0.25,
            jump_speed: 5.6,
            coyote: 0.15,
            buffer: 0.15,
            slope_limit_deg: 48.0,
            snap: 0.5,
            stand_height: 1.72,
            crouch_height: 1.15,
        }
    }
}

impl Tuning {
    /// Cosine of the slope limit: ground whose normal has less "up" than this is too steep.
    pub fn min_normal_up(&self) -> f64 {
        self.slope_limit_deg.clamp(5.0, 89.0).to_radians().cos()
    }
}

/// What the motor wants this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Step {
    /// new velocity (horizontal from the motor, vertical from gravity and jumps)
    pub vel: DVec3,
    /// a jump started this frame
    pub jumped: bool,
}

/// The motor: tuning plus the little state jumps need.
#[derive(Clone, Debug)]
pub struct Motor {
    pub tuning: Tuning,
    pub stance: Stance,
    /// seconds since the character last stood on the ground (0 while on it)
    pub since_ground: f64,
    /// seconds since jump was last pressed (infinite when no press is waiting)
    pub since_jump_press: f64,
    jump_was_down: bool,
    /// a jump has been used since the character left the ground (no second jump from coyote time)
    pub jumped_in_air: bool,
    /// landed this frame, and how fast it was falling (m/s)
    pub landed: Option<f64>,
    /// on ground too steep to stand on: sliding down
    pub sliding: bool,
    /// the speed tier asked for this frame: "idle", "walk", "run", "sprint" (for animation)
    pub pace: &'static str,
    /// aiming: the pace is held to `Tuning::aim`
    pub aiming: bool,
    /// how steeply the ground has risen along the way walked lately (rise over run, + uphill)
    pub grade: f64,
}

impl Motor {
    pub fn new(tuning: Tuning) -> Motor {
        Motor { tuning, stance: Stance::Stand, since_ground: 0.0, since_jump_press: f64::INFINITY, jump_was_down: false, jumped_in_air: false, landed: None, sliding: false, pace: "idle", aiming: false, grade: 0.0 }
    }

    /// Eye (capsule) height for the stance.
    pub fn height(&self) -> f32 {
        match self.stance {
            Stance::Stand => self.tuning.stand_height,
            Stance::Crouch => self.tuning.crouch_height,
        }
    }

    /// Target speed (m/s) for the stick and the held modifiers. A partly pushed stick moves proportionally slower,
    /// so a gamepad walks with a light push and runs with a full one.
    pub fn target_speed(&mut self, stick: f64, sprint: bool, walk: bool) -> f64 {
        let t = &self.tuning;
        let stick = stick.clamp(0.0, 1.0);
        if stick < 1e-3 {
            self.pace = "idle";
            return 0.0;
        }
        let (pace, top) = if self.stance == Stance::Crouch {
            ("walk", t.crouch)
        } else if walk {
            ("walk", t.walk)
        } else if sprint {
            ("sprint", t.sprint)
        } else {
            ("run", t.run)
        };
        let top = if self.aiming && t.aim > 0.0 && self.stance == Stance::Stand { top.min(t.aim) } else { top };
        let v = top * stick;
        self.pace = if self.stance == Stance::Stand && !walk && !sprint && v < (t.walk + t.run) * 0.5 { "walk" } else { pace };
        v
    }

    /// The ground walked over since last frame: `run` metres along and `rise` up. Smoothed over the last half metre or so,
    /// so single steps and pebbles do not count.
    pub fn walked(&mut self, run: f64, rise: f64) {
        if run > 1e-4 {
            let g = (rise / run).clamp(-1.5, 1.5);
            self.grade += (g - self.grade) * (1.0 - (-run / 0.7).exp());
        }
    }

    /// How much of the pace a slope leaves: hard work uphill, careful steps down a steep one.
    pub fn slope_factor(&self) -> f64 {
        let g = self.grade;
        if g > 0.0 { (1.0 - 0.5 * (g - 0.06).max(0.0)).max(0.62) } else { (1.0 - 0.4 * (-g - 0.3).max(0.0)).max(0.75) }
    }

    /// Update the jump timers and say whether a jump starts now. `on_ground` is the state before this frame's move.
    pub fn want_jump(&mut self, jump_down: bool, on_ground: bool, dt: f64) -> bool {
        if on_ground {
            self.since_ground = 0.0;
            self.jumped_in_air = false;
        } else {
            self.since_ground += dt;
        }
        if jump_down && !self.jump_was_down {
            self.since_jump_press = 0.0;
        } else {
            self.since_jump_press += dt;
        }
        self.jump_was_down = jump_down;
        let can = !self.jumped_in_air && (on_ground || self.since_ground <= self.tuning.coyote);
        if can && self.since_jump_press <= self.tuning.buffer {
            self.since_jump_press = f64::INFINITY;
            self.jumped_in_air = true;
            self.since_ground = f64::INFINITY;
            return true;
        }
        false
    }

    /// One frame of walking: the new velocity. `heading` and `right` are the camera's horizontal axes,
    /// `fwd`/`side` the stick, `g_net` the downward acceleration left after buoyancy, `wade` 0..1 how much
    /// the water slows the walk.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, vel: DVec3, up: DVec3, heading: DVec3, right: DVec3, fwd: f64, side: f64, sprint: bool, walk: bool, jump: bool, on_ground: bool, g_net: f64, wade: f64, dt: f64) -> Step {
        let dir = wish_dir(heading, right, fwd, side);
        let stick = (fwd * fwd + side * side).sqrt().min(1.0);
        let speed = self.target_speed(stick, sprint, walk) * (1.0 - 0.55 * wade.clamp(0.0, 1.0)) * self.slope_factor();
        let wish = dir * speed;
        let mut vv = vel.dot(up);
        let horiz = vel - up * vv;
        let (a, d) = if on_ground { (self.tuning.accel, self.tuning.decel) } else { (self.tuning.accel * self.tuning.air_control, self.tuning.accel * self.tuning.air_control * 0.5) };
        // up to a run the start is brisk; the last metres a second of a sprint take a few strides
        let fast = horiz.length() >= self.tuning.run - 1e-6;
        let over = ((horiz.length() - self.tuning.run) / (self.tuning.sprint - self.tuning.run).max(0.1)).clamp(0.0, 1.0);
        let a = if on_ground && fast { a * 0.6 * (1.0 - 0.85 * over) } else { a };
        let new_h = approach(horiz, wish, a, d, dt);
        vv -= g_net * dt;
        let jumped = self.want_jump(jump, on_ground, dt);
        if jumped {
            vv = vv.max(0.0) + self.tuning.jump_speed;
            // (a crouched jump stands the character up)
            self.stance = Stance::Stand;
        }
        Step { vel: new_h + up * vv, jumped }
    }
}

/// Camera-relative movement direction: the stick turned by the camera's heading, unit length (zero for no input).
pub fn wish_dir(heading: DVec3, right: DVec3, fwd: f64, side: f64) -> DVec3 {
    (heading * fwd + right * side).normalize_or_zero()
}

/// Move a horizontal velocity towards the wished one: at `accel` m/s^2 while speeding up along it, at `decel`
/// for the part that has to go (stopping, turning). Frame-rate independent for constant input (a linear ramp).
pub fn approach(cur: DVec3, wish: DVec3, accel: f64, decel: f64, dt: f64) -> DVec3 {
    let diff = wish - cur;
    let l = diff.length();
    if l < 1e-9 {
        return wish;
    }
    // speeding up when the wish is longer than the current velocity along it
    let rate = if wish.length_squared() > cur.length_squared() && wish.dot(cur) >= 0.0 { accel } else { decel };
    let stepv = rate * dt;
    if stepv >= l { wish } else { cur + diff / l * stepv }
}

/// Turn a horizontal facing towards a target direction by at most `rate` radians per second. Both are unit
/// vectors perpendicular to `up`. Returns the new facing.
pub fn turn_towards(facing: DVec3, target: DVec3, up: DVec3, rate: f64, dt: f64) -> DVec3 {
    let f = (facing - up * facing.dot(up)).normalize_or_zero();
    let t = (target - up * target.dot(up)).normalize_or_zero();
    if t == DVec3::ZERO {
        return if f == DVec3::ZERO { facing } else { f };
    }
    if f == DVec3::ZERO {
        return t;
    }
    let angle = f.dot(t).clamp(-1.0, 1.0).acos();
    let max = rate * dt;
    if angle <= max {
        return t;
    }
    // turn about up, the short way round (left or right)
    let sign = if f.cross(t).dot(up) >= 0.0 { 1.0 } else { -1.0 };
    let q = glam::DQuat::from_axis_angle(up, sign * max);
    (q * f).normalize()
}

#[cfg(test)]
/// Is ground with this unit normal (and `up`) walkable under the slope limit?
pub fn walkable(normal: DVec3, up: DVec3, t: &Tuning) -> bool {
    normal.dot(up) >= t.min_normal_up()
}

/// On a slope too steep to stand on: the velocity without its uphill part, plus a slide down the slope at
/// up to `slide` m/s. `normal` is the ground normal.
pub fn slide(vel: DVec3, normal: DVec3, up: DVec3, slide: f64, dt: f64) -> DVec3 {
    // (the normal's horizontal part points downhill)
    let downhill = (normal - up * normal.dot(up)).normalize_or_zero();
    if downhill == DVec3::ZERO {
        return vel;
    }
    let along = vel.dot(downhill);
    let mut v = vel;
    if along < 0.0 {
        v -= downhill * along; // no walking up it
    }
    let along = v.dot(downhill);
    if along < slide {
        v += downhill * ((slide - along).min(9.0 * dt));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: DVec3 = DVec3::Y;
    const DT: f64 = 1.0 / 60.0;

    #[test]
    fn movement_is_relative_to_the_camera() {
        // camera looking east (+X): pushing forward walks east, right walks south (+Z)
        let heading = DVec3::X;
        let right = heading.cross(UP);
        assert!((wish_dir(heading, right, 1.0, 0.0) - DVec3::X).length() < 1e-9);
        assert!((wish_dir(heading, right, 0.0, 1.0) - DVec3::Z).length() < 1e-9);
        // diagonal is unit length, not faster
        let d = wish_dir(heading, right, 1.0, 1.0);
        assert!((d.length() - 1.0).abs() < 1e-9 && d.x > 0.0 && d.z > 0.0);
        assert_eq!(wish_dir(heading, right, 0.0, 0.0), DVec3::ZERO);
        // turn the camera round: forward follows it
        let heading = -DVec3::Z;
        assert!((wish_dir(heading, heading.cross(UP), 1.0, 0.0) + DVec3::Z).length() < 1e-9);
    }

    #[test]
    fn accelerates_and_stops_on_curves() {
        let mut m = Motor::new(Tuning::default());
        let (h, r) = (DVec3::X, DVec3::X.cross(UP));
        let mut v = DVec3::ZERO;
        let mut t = 0.0;
        while v.length() < m.tuning.run - 1e-6 {
            v = m.step(v, UP, h, r, 1.0, 0.0, false, false, false, true, 0.0, 0.0, DT).vel;
            t += DT;
            assert!(t < 2.0, "never reached run speed");
        }
        let expect = m.tuning.run / m.tuning.accel;
        assert!((t - expect).abs() < 2.0 * DT, "ramp took {t} s, expected {expect}");
        // let go: stops within run/decel seconds
        let mut t = 0.0;
        while v.length() > 1e-9 {
            v = m.step(v, UP, h, r, 0.0, 0.0, false, false, false, true, 0.0, 0.0, DT).vel;
            t += DT;
        }
        assert!(t <= m.tuning.run / m.tuning.decel + 2.0 * DT);
        // the same ramp at 144 fps reaches the same speed at the same time
        let mut a = DVec3::ZERO;
        let mut b = DVec3::ZERO;
        for _ in 0..6 {
            a = m.step(a, UP, h, r, 1.0, 0.0, false, false, false, true, 0.0, 0.0, 1.0 / 30.0).vel;
        }
        for _ in 0..24 {
            b = m.step(b, UP, h, r, 1.0, 0.0, false, false, false, true, 0.0, 0.0, 1.0 / 120.0).vel;
        }
        assert!((a.length() - b.length()).abs() < 0.05, "{} vs {}", a.length(), b.length());
    }

    #[test]
    fn sprints_build_up_and_slopes_cost_pace() {
        let mut m = Motor::new(Tuning::default());
        let (h, r) = (DVec3::X, DVec3::X.cross(UP));
        let mut v = DVec3::ZERO;
        let (mut at_run, mut at_sprint) = (0.0, 0.0);
        let mut t = 0.0;
        while at_sprint == 0.0 {
            v = m.step(v, UP, h, r, 1.0, 0.0, true, false, false, true, 0.0, 0.0, DT).vel;
            t += DT;
            assert!(t < 3.0, "never reached the sprint: {}", v.length());
            if at_run == 0.0 && v.length() >= m.tuning.run { at_run = t }
            if v.length() >= m.tuning.sprint - 1e-6 { at_sprint = t }
        }
        assert!(at_sprint - at_run > 1.6 * at_run * (m.tuning.sprint - m.tuning.run) / m.tuning.run, "run {at_run} s, sprint {at_sprint} s");
        // uphill is slower, a gentle way down is not, a steep one a little
        let level = m.slope_factor();
        for _ in 0..100 { m.walked(0.1, 0.05) }
        let uphill = m.slope_factor();
        for _ in 0..100 { m.walked(0.1, -0.02) }
        assert_eq!((level, m.slope_factor()), (1.0, 1.0));
        assert!(uphill < 0.85 && uphill >= 0.62, "{uphill}");
        // one step up hardly shows
        m.grade = 0.0;
        m.walked(0.05, 0.17);
        assert!(m.slope_factor() > 0.95);
        m.grade = 0.0;
        // aiming holds the pace down
        m.aiming = true;
        assert_eq!(m.target_speed(1.0, true, false), m.tuning.aim);
        assert_eq!(m.target_speed(1.0, false, true), m.tuning.walk);
    }

    #[test]
    fn speed_tiers() {
        let mut m = Motor::new(Tuning::default());
        assert_eq!(m.target_speed(1.0, false, false), m.tuning.run);
        assert_eq!(m.pace, "run");
        assert_eq!(m.target_speed(1.0, true, false), m.tuning.sprint);
        assert_eq!(m.pace, "sprint");
        assert_eq!(m.target_speed(1.0, false, true), m.tuning.walk);
        assert_eq!(m.pace, "walk");
        // a light push on the stick walks
        let v = m.target_speed(0.3, false, false);
        assert!(v < m.tuning.walk + 0.1 && m.pace == "walk", "{v} {}", m.pace);
        assert_eq!(m.target_speed(0.0, true, false), 0.0);
        assert_eq!(m.pace, "idle");
        m.stance = Stance::Crouch;
        assert_eq!(m.target_speed(1.0, true, false), m.tuning.crouch, "no sprinting crouched");
        assert!(m.height() < m.tuning.stand_height);
    }

    #[test]
    fn coyote_time_allows_a_late_jump() {
        let mut m = Motor::new(Tuning::default());
        // on the ground, then walk off an edge
        assert!(!m.want_jump(false, true, DT));
        for _ in 0..5 {
            assert!(!m.want_jump(false, false, DT));
        }
        // 5 frames (0.083 s) after leaving the ground: still jumps
        assert!(m.want_jump(true, false, DT), "coyote jump");
        // no second jump in the air
        assert!(!m.want_jump(false, false, DT));
        assert!(!m.want_jump(true, false, DT), "no double jump");
        // too late: 0.3 s after the edge
        let mut m = Motor::new(Tuning::default());
        m.want_jump(false, true, DT);
        for _ in 0..18 {
            m.want_jump(false, false, DT);
        }
        assert!(!m.want_jump(true, false, DT), "past coyote time");
    }

    #[test]
    fn jump_buffer_remembers_an_early_press() {
        let mut m = Motor::new(Tuning::default());
        // falling, press jump 4 frames before landing, keep holding
        m.since_ground = 1.0;
        m.jumped_in_air = true;
        assert!(!m.want_jump(true, false, DT));
        for _ in 0..3 {
            assert!(!m.want_jump(true, false, DT));
        }
        assert!(m.want_jump(true, true, DT), "the buffered press jumps on landing");
        // a press long before landing is forgotten; holding the button does not bunny-hop
        let mut m = Motor::new(Tuning::default());
        m.since_ground = 1.0;
        m.jumped_in_air = true;
        m.want_jump(true, false, DT);
        for _ in 0..30 {
            m.want_jump(true, false, DT);
        }
        assert!(!m.want_jump(true, true, DT), "stale press");
        assert!(!m.want_jump(true, true, DT), "held, not pressed");
        m.want_jump(false, true, DT);
        assert!(m.want_jump(true, true, DT), "a fresh press on the ground");
    }

    #[test]
    fn jumping_sets_vertical_speed_and_stands_up() {
        let mut m = Motor::new(Tuning::default());
        m.stance = Stance::Crouch;
        let s = m.step(DVec3::ZERO, UP, DVec3::X, DVec3::Z, 0.0, 0.0, false, false, true, true, 19.6, 0.0, DT);
        assert!(s.jumped && (s.vel.y - m.tuning.jump_speed).abs() < 1e-9);
        assert_eq!(m.stance, Stance::Stand);
    }

    #[test]
    fn slope_rules() {
        let t = Tuning::default();
        let n = |deg: f64| DVec3::new(deg.to_radians().sin(), deg.to_radians().cos(), 0.0);
        assert!(walkable(n(10.0), UP, &t));
        assert!(walkable(n(45.0), UP, &t));
        assert!(!walkable(n(60.0), UP, &t));
        // on a 60 degree slope facing down +X: walking uphill (-X) is cancelled and the character slides down
        let v = slide(DVec3::new(-3.0, 0.0, 1.0), n(60.0), UP, 4.0, DT);
        assert!(v.x > -1e-9, "no uphill progress: {v:?}");
        assert!((v.z - 1.0).abs() < 1e-9, "sideways movement kept");
        let mut v = DVec3::ZERO;
        for _ in 0..120 {
            v = slide(v, n(60.0), UP, 4.0, DT);
        }
        assert!((v.x - 4.0).abs() < 1e-6, "slides at the slide speed: {v:?}");
    }

    #[test]
    fn turning_has_a_rate() {
        let rate = 360f64.to_radians();
        let f = turn_towards(DVec3::X, DVec3::Z, UP, rate, 0.1);
        let ang = f.dot(DVec3::X).clamp(-1.0, 1.0).acos().to_degrees();
        assert!((ang - 36.0).abs() < 1e-6, "turned {ang} degrees in 0.1 s");
        assert!(f.z > 0.0, "the short way round");
        assert!((turn_towards(DVec3::X, DVec3::Z, UP, rate, 1.0) - DVec3::Z).length() < 1e-9);
        let f = turn_towards(DVec3::X, -DVec3::Z, UP, rate, 0.1);
        assert!(f.z < 0.0, "turns left too");
        // no target: keeps facing
        assert_eq!(turn_towards(DVec3::X, DVec3::ZERO, UP, rate, 0.1), DVec3::X);
    }
}
